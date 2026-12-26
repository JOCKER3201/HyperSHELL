// hyper-shell, no QML counterpart: both shells in HyperTK's test rig, for comparison.
//
//! `cargo xtask shell` and `cargo xtask compare`: the QML shell (`qs -p <tree>`) and the Rust shell (`hyper-shell`)
//! in HyperTK's rig (labwc headless with Hyprland nested in it, a private bus and runtime directory), never in the
//! user's session, with the same private `HOME` layout for both:
//!
//! - the rig's private `HOME` and XDG directories (fresh at every start): no settings.json (the QML reads
//!   `$XDG_CONFIG_HOME/hyper-shell/settings.json`, HyperDE's `HYPER_SHELL_CONFIG_DIR` is not set) and an empty dconf
//!   database (the Rust shell's, written by HyperTK's `hypertk-dconf-service` on the rig's bus);
//! - `XDG_DATA_DIRS` holding only the fixture applications (`Rig Browser`, `Rig Files`, `Rig Terminal`, one of each
//!   kind the dock's first places want, each starting `hypertk-toplevel` with its own app id) and an empty
//!   `XDG_CONFIG_DIRS` (no system mimeapps.list), so the dock's first apps are these three on any machine;
//! - the rig's bus as the system bus too (`DBUS_SYSTEM_BUS_ADDRESS`), so neither shell sees the machine's battery or
//!   network;
//! - what the QML shell's `tools/nested.sh` gives the shell: `XDG_CURRENT_DESKTOP=Hyprland`,
//!   `XDG_SESSION_TYPE=wayland`, `QT_QPA_PLATFORM=wayland` (QML), `HYPER_SHELL_DISPLAYS` with the outputs' diagonals
//!   (virtual outputs report no physical size), and the `HYPER_SHELL_*` variables: `HYPER_SHELL_MODULES` (default
//!   `Wallpaper`, P1's modules), `HYPER_SHELL_INPUT` (default a pointer and a keyboard, so the layout does not depend
//!   on the rig's devices);
//! - optionally a running application (`hypertk-toplevel --app-id org.example.RigRunning`, no desktop entry);
//! - the safety defaults, unless the options or the scenes give their own: a stand-in rfkill
//!   (`HYPER_SHELL_RFKILL`, never the machine's `/dev/rfkill`) and empty LED and backlight trees
//!   (`HYPER_SHELL_LEDS_DIR`, `HYPER_SHELL_BACKLIGHT_DIR`), so neither shell can switch the machine's radios, torch or
//!   backlight; the QML shell, which sets the backlight with `brightnessctl` by name, gets a `brightnessctl` that finds
//!   no device first in its `PATH` (unless the options or the scenes give a `PATH`).
//!
//! The binaries are built first (`cargo build --offline`): `hyper-shell` here, `hypertk-dconf-service` and
//! `hypertk-toplevel` in HyperTK (`../hypertk`, `--hypertk-dir`), into `$CARGO_TARGET_DIR` (else this workspace's
//! `target/`). The QML tree is `../hyper-shell` (`--qml-dir`); `qs` is found through `$HYPER_SHELL_QS`, else `PATH`.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use hypertk_xtask::rig::{Rig, RigOptions, RigOutput, find_program};

/// The usage of `cargo xtask shell` and `cargo xtask compare`.
pub const USAGE: &str = "\
cargo xtask shell start qml|rust [options]
                          start a rig (instance `shell-qml` or `shell-rust`), the
                          shell and the fixtures in it, and leave them running;
                          `cargo xtask rig screenshot|exec|stop --instance ...`
                          reach it
cargo xtask compare [--out DIR] [options]
                          run the QML shell, then the Rust shell, each in a fresh
                          rig with the same outputs and fixtures, and save per
                          shell the screenshot of every output once the shell is
                          complete (its layers, the dock's applications) and the
                          screens stayed unchanged for 3 s, the layers, monitors
                          and clients (hyprctl -j) and the log under
                          DIR/<qml|rust>/ (default target/compare); then drive
                          both through the scenes (DIR/<qml|rust>/scenes/) and
                          measure every pair of screenshots and state texts
                          (DIR/report.txt, DIR/diff/)

options:
  --output WxH@SCALE      an output (repeatable; default 1280x720@1 and
                          1920x1080@1.5)
  --display NAME=INCHES   an output's diagonal for HYPER_SHELL_DISPLAYS (repeatable)
  --modules LIST          HYPER_SHELL_MODULES (default the ported modules:
                          Wallpaper,Notifications,Shade,AppDrawer,Home,Recents,
                          Navigation,Osd,PowerMenu)
  --scenes LIST|all|none  the scenes compare runs after the desktop phases
                          (default all: shade-notifications, shade-quick-settings,
                          tile-details, heads-up, notification-list, osd,
                          power-menu, tray, app-drawer, home-folder, recents,
                          navigation, home-button, tray-fade,
                          navigation-quick, phone-band), each on every output
  --only qml|rust         compare: run only this shell and measure it against
                          the other shell's last run in DIR
  --input JSON            HYPER_SHELL_INPUT (default a pointer and a keyboard)
  --env NAME=VALUE        another variable for both shells (repeatable), for
                          example HYPER_SHELL_DEBUG=1
  --no-toplevel           no running application
  --renderer NAME         labwc's renderer (default gles2)
  --instance NAME         the rig instance
  --qml-dir DIR           the QML shell's tree (default ../hyper-shell)
  --hypertk-dir DIR       HyperTK's workspace (default ../hypertk)
  --no-build              use the binaries as they are
  --timeout SECONDS       how long to wait for the shell and for the screen to
                          settle (default 60)
";

/// The input devices both shells are told they have.
pub const DEFAULT_INPUT: &str =
    r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The modules ported so far (`shell.qml`'s `allModules` without Lock and Keyboard, phases P4 and later).
pub const DEFAULT_MODULES: &str =
    "Wallpaper,Notifications,Shade,AppDrawer,Home,Recents,Navigation,Osd,PowerMenu";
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

/// Which shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellKind {
    /// The QML shell under Quickshell.
    Qml,
    /// The Rust shell.
    Rust,
}

impl ShellKind {
    /// `qml` or `rust`.
    pub fn name(self) -> &'static str {
        match self {
            ShellKind::Qml => "qml",
            ShellKind::Rust => "rust",
        }
    }

    fn parse(text: &str) -> Option<ShellKind> {
        match text {
            "qml" => Some(ShellKind::Qml),
            "rust" => Some(ShellKind::Rust),
            _ => None,
        }
    }
}

/// The parsed options of `shell` and `compare`.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub outputs: Vec<RigOutput>,
    pub displays: Vec<(String, f64)>,
    pub modules: String,
    pub input: String,
    pub env: Vec<(String, String)>,
    pub toplevel: bool,
    pub renderer: Option<String>,
    pub instance: Option<String>,
    pub qml_dir: Option<PathBuf>,
    pub hypertk_dir: Option<PathBuf>,
    pub build: bool,
    pub timeout: Duration,
    pub out: Option<PathBuf>,
    /// The scenes `compare` runs after the desktop phases ([`crate::scenes::SCENES`]).
    pub scenes: Vec<String>,
    /// `compare --only qml|rust`: run that shell only and measure it against the other's last run.
    pub only: Option<ShellKind>,
    pub rest: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            outputs: Vec::new(),
            displays: Vec::new(),
            modules: DEFAULT_MODULES.to_owned(),
            input: DEFAULT_INPUT.to_owned(),
            env: Vec::new(),
            toplevel: true,
            renderer: None,
            instance: None,
            qml_dir: None,
            hypertk_dir: None,
            build: true,
            timeout: Duration::from_secs(60),
            out: None,
            scenes: crate::scenes::SCENES
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
            only: None,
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

/// Parses the options after `shell start qml|rust` or `compare`.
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
            "--modules" => options.modules = value("--modules")?,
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
            "--renderer" => options.renderer = Some(value("--renderer")?),
            "--instance" => options.instance = Some(value("--instance")?),
            "--qml-dir" => options.qml_dir = Some(PathBuf::from(value("--qml-dir")?)),
            "--hypertk-dir" => options.hypertk_dir = Some(PathBuf::from(value("--hypertk-dir")?)),
            "--no-build" => options.build = false,
            "--out" => options.out = Some(PathBuf::from(value("--out")?)),
            "--scenes" => options.scenes = crate::scenes::parse_scenes(&value("--scenes")?)?,
            "--only" => {
                let text = value("--only")?;
                options.only = Some(
                    ShellKind::parse(&text)
                        .ok_or_else(|| format!("--only: `{text}` is not qml or rust"))?,
                );
            }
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

/// `HYPER_SHELL_DISPLAYS`: `{"<output>": {"diagonal": <inches>}}`, as `tools/nested.sh` writes it.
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
    /// The QML shell's tree.
    pub qml: PathBuf,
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
            qml: options
                .qml_dir
                .clone()
                .unwrap_or_else(|| root.join("../hyper-shell")),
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

/// Builds the binaries both shells' runs need.
fn build(paths: &Paths) -> io::Result<()> {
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
            .args(["build", "--offline", "-p", "hyper-shell", "--target-dir"])
            .arg(&paths.target),
        "hyper-shell",
    )?;
    run(
        Command::new(cargo())
            .current_dir(&paths.hypertk)
            .args([
                "build",
                "--offline",
                "-p",
                "hypertk-dconf",
                "--bin",
                "hypertk-dconf-service",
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
            .arg(&paths.target),
        "hypertk-dconf-service, hypertk-toplevel, hypertk-pointer and hypertk-keyboard",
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
    for (id, entry) in crate::scenes::extra_apps(toplevel) {
        fs::write(applications.join(format!("{id}.desktop")), entry)?;
    }
    Ok((data, config))
}

/// The variables of the safety defaults (see the module documentation).
pub const SAFETY_VARIABLES: [&str; 3] = [
    "HYPER_SHELL_RFKILL",
    "HYPER_SHELL_LEDS_DIR",
    "HYPER_SHELL_BACKLIGHT_DIR",
];

/// The directory of the safety defaults' programs (a `brightnessctl` that finds no device).
pub fn safety_bin(state_dir: &Path) -> PathBuf {
    state_dir.join("fixture").join("safety").join("bin")
}

/// Writes the safety defaults into `<state>/fixture/safety` (after [`write_fixtures`], which renews `fixture/`) and
/// returns their variables: a stand-in rfkill whose `-J` prints a Bluetooth and a Wi-Fi radio
/// ([`crate::scenes::RFKILL_JSON`]) and whose `block all` / `unblock all` change that listing, and two empty trees.
pub fn write_safety_fixtures(state_dir: &Path) -> io::Result<Vec<(String, String)>> {
    use std::os::unix::fs::PermissionsExt;
    let safety = state_dir.join("fixture").join("safety");
    let leds = safety.join("leds");
    let backlight = safety.join("backlight");
    fs::create_dir_all(&leds)?;
    fs::create_dir_all(&backlight)?;
    let unblocked = crate::scenes::RFKILL_JSON.to_owned();
    fs::write(safety.join("rfkill.json"), &unblocked)?;
    fs::write(safety.join("rfkill-unblocked.json"), &unblocked)?;
    fs::write(
        safety.join("rfkill-blocked.json"),
        unblocked.replace("\"soft\": \"unblocked\"", "\"soft\": \"blocked\""),
    )?;
    // A `brightnessctl` that finds no backlight: the QML shell looks for its device and sets it with the program found
    // in `PATH` (the Rust shell writes the tree above or asks logind).
    let bin = safety_bin(state_dir);
    fs::create_dir_all(&bin)?;
    let brightnessctl = bin.join("brightnessctl");
    fs::write(&brightnessctl, "#!/bin/sh\nexit 1\n")?;
    fs::set_permissions(&brightnessctl, fs::Permissions::from_mode(0o755))?;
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
    let text = |path: &Path| path.display().to_string();
    Ok(vec![
        (SAFETY_VARIABLES[0].to_owned(), text(&rfkill)),
        (SAFETY_VARIABLES[1].to_owned(), text(&leds)),
        (SAFETY_VARIABLES[2].to_owned(), text(&backlight)),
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

/// The variables a shell gets on top of the rig's client environment.
pub fn shell_env(
    kind: ShellKind,
    options: &Options,
    data: &Path,
    config: &Path,
    bus: Option<&str>,
    data_dir: &Path,
) -> Vec<(String, String)> {
    let mut env = vec![
        ("XDG_DATA_DIRS".to_owned(), data.display().to_string()),
        ("XDG_CONFIG_DIRS".to_owned(), config.display().to_string()),
        ("XDG_CURRENT_DESKTOP".to_owned(), "Hyprland".to_owned()),
        ("XDG_SESSION_TYPE".to_owned(), "wayland".to_owned()),
        ("HYPER_SHELL_MODULES".to_owned(), options.modules.clone()),
        ("HYPER_SHELL_INPUT".to_owned(), options.input.clone()),
        (
            "HYPER_SHELL_DISPLAYS".to_owned(),
            displays_json(&options.displays),
        ),
    ];
    if let Some(bus) = bus {
        env.push(("DBUS_SYSTEM_BUS_ADDRESS".to_owned(), bus.to_owned()));
    }
    env.extend(options.env.iter().cloned());
    match kind {
        ShellKind::Qml => {
            env.push(("QT_QPA_PLATFORM".to_owned(), "wayland".to_owned()));
        }
        ShellKind::Rust => {
            env.push((
                "HYPER_SHELL_DATA_DIR".to_owned(),
                data_dir.display().to_string(),
            ));
            env.push(("HYPERTK_LOG".to_owned(), "info".to_owned()));
            env.push(("VK_DRIVER_FILES".to_owned(), vulkan_drivers()));
        }
    }
    env
}

/// A shell and its helpers running in a rig.
pub struct RunningShell {
    pub log: PathBuf,
    children: Vec<(&'static str, Child)>,
}

impl RunningShell {
    /// Ends the shell and its helpers (SIGTERM, SIGKILL after 5 s).
    pub fn stop(mut self) {
        stop_children(&mut self.children);
    }

    /// Leaves everything running (the rig's teardown ends it).
    pub fn detach(mut self) {
        self.children.clear();
    }
}

impl Drop for RunningShell {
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

/// Whether `hyprctl layers -j` (its text) shows a layer surface of `namespace` on `output`; `outputs` are all the
/// outputs' names, the top-level members of the JSON object. (A plain text search keeps this crate's dependencies
/// as they are; output names and namespaces hold no white space or quotes.)
pub fn layers_show(layers_json: &str, outputs: &[String], output: &str, namespace: &str) -> bool {
    let text: String = layers_json.chars().filter(|c| !c.is_whitespace()).collect();
    let key = |name: &str| format!("\"{name}\":{{\"levels\"");
    let Some(start) = text.find(&key(output)) else {
        return false;
    };
    let end = outputs
        .iter()
        .filter_map(|other| text.find(&key(other)))
        .filter(|&position| position > start)
        .min()
        .unwrap_or(text.len());
    text[start..end].contains(&format!("\"namespace\":\"{namespace}\""))
}

/// The layers every output shows once a shell with `modules` is up.
pub fn expected_layers(modules: &str) -> Vec<&'static str> {
    let mut layers = vec!["hyper-shell:frame"];
    if modules
        .split(',')
        .any(|module| module.trim() == "Wallpaper")
    {
        layers.push("hyper-shell:wallpaper");
    }
    layers
}

/// HyperDE's layer rules for hyper-shell (its Hyprland configuration, `base/finish.lua`, with hyper-shell as the
/// shell): no compositor animation of the shell's surfaces, the desktop under the frame, both under the shell's other
/// overlays, the on-screen keyboard above them; and its layer setting for hyper-shell sessions: a Top-layer surface
/// that maps or moves into the Top layer over a fullscreen window stays under it (Hyprland's
/// `layers:allow_new_top_layers_over_existing_fullscreen`, true by default; the shell brings itself up over such a
/// window in the overlay layer). The rig's Hyprland has no configuration of its own.
pub const HYPERDE_LAYER_RULES: [&str; 5] = [
    r#"hl.layer_rule({ name = "hyper-shell-no-anim", match = { namespace = "^hyper-shell:.*$" }, no_anim = true })"#,
    r#"hl.layer_rule({ name = "hyper-shell-desktop-order", match = { namespace = "^hyper-shell:wallpaper$" }, order = 2 })"#,
    r#"hl.layer_rule({ name = "hyper-shell-frame-order", match = { namespace = "^hyper-shell:frame$" }, order = 1 })"#,
    r#"hl.layer_rule({ name = "hyper-shell-keyboard-order", match = { namespace = "^hyper-shell:keyboard$" }, order = -1 })"#,
    "hl.config({ layers = { allow_new_top_layers_over_existing_fullscreen = false } })",
];

/// Applies [`HYPERDE_LAYER_RULES`] in a rig (`hyprctl eval`), before either shell starts.
pub fn apply_layer_rules(rig: &Rig) -> io::Result<()> {
    for rule in HYPERDE_LAYER_RULES {
        let output = rig.hyprctl(&["eval", rule])?;
        let answer = String::from_utf8_lossy(&output.stdout);
        if answer.trim() != "ok" {
            return Err(io::Error::other(format!(
                "hyprctl eval {rule}: {}",
                answer.trim()
            )));
        }
    }
    Ok(())
}

/// HyperDE's keys for hyper-shell sessions (its `base/finish.lua`, with the owner's notes on the changes after P3,
/// entry 5: a lone Super, on its release, shows the desktop over the windows and brings them back; Super+Space opens
/// all apps), as `hyprctl eval` Lua lines: `ipc` is the command line that reaches the shell's IPC (`hyper-shell ipc`
/// or `qs ipc -p TREE call`), run by Hyprland's `exec_cmd` (through `sh -c`).
pub fn key_binds(ipc: &str) -> [String; 4] {
    let exec = |call: &str| format!("hl.dsp.exec_cmd([==[{ipc} {call}]==])");
    [
        r#"hl.unbind("Super_L")"#.to_owned(),
        format!(
            r#"hl.bind("Super_L", {}, {{ release = true, description = "Desktop" }})"#,
            exec("shell toggleHome")
        ),
        r#"hl.unbind("SUPER + space")"#.to_owned(),
        format!(
            r#"hl.bind("SUPER + space", {}, {{ description = "All apps" }})"#,
            exec("shell drawer")
        ),
    ]
}

/// A path quoted for `sh -c`.
fn sh_quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// Binds [`key_binds`] in a rig for the shell `kind` (`hyprctl eval`), before it starts.
pub fn apply_key_binds(rig: &Rig, kind: ShellKind, paths: &Paths) -> io::Result<()> {
    let ipc = match kind {
        ShellKind::Rust => format!("{} ipc", sh_quoted(&paths.binary("hyper-shell"))),
        ShellKind::Qml => {
            let qs = find_program("qs", "HYPER_SHELL_QS").unwrap_or_else(|| "qs".into());
            format!("{} ipc -p {} call", sh_quoted(&qs), sh_quoted(&paths.qml))
        }
    };
    for line in key_binds(&ipc) {
        let output = rig.hyprctl(&["eval", &line])?;
        let answer = String::from_utf8_lossy(&output.stdout);
        if answer.trim() != "ok" {
            return Err(io::Error::other(format!(
                "hyprctl eval {line}: {}",
                answer.trim()
            )));
        }
    }
    Ok(())
}

/// The whole environment of a shell [`start_shell`] starts: [`shell_env`], then `extra_env` (which wins over the
/// options' own), then the safety defaults for every variable of [`SAFETY_VARIABLES`] that neither gives
/// ([`write_safety_fixtures`], written under `state_dir`). The QML shell also gets [`safety_bin`] in front of `path`
/// (the rig's `PATH`) unless the options or `extra_env` give a `PATH` of their own.
fn start_env(
    kind: ShellKind,
    options: &Options,
    (data, config, data_dir): (&Path, &Path, &Path),
    bus: Option<&str>,
    extra_env: &[(String, String)],
    state_dir: &Path,
    path: &str,
) -> io::Result<Vec<(String, String)>> {
    let mut env = shell_env(kind, options, data, config, bus, data_dir);
    env.extend(extra_env.iter().cloned());
    add_defaults(&mut env, write_safety_fixtures(state_dir)?);
    if kind == ShellKind::Qml {
        let bin = safety_bin(state_dir);
        add_defaults(
            &mut env,
            vec![("PATH".to_owned(), format!("{}:{path}", bin.display()))],
        );
    }
    Ok(env)
}

/// Starts a shell (and, for the Rust shell, its dconf writer) in a started rig with HyperDE's layer rules and keys, the
/// variables of [`shell_env`] and `extra_env` (both shells get the same), the safety defaults for what neither gives
/// ([`write_safety_fixtures`]), and waits until every output shows the shell's layers.
pub fn start_shell(
    rig: &Rig,
    kind: ShellKind,
    options: &Options,
    paths: &Paths,
    extra_env: &[(String, String)],
) -> io::Result<RunningShell> {
    apply_layer_rules(rig)?;
    apply_key_binds(rig, kind, paths)?;
    let (data, config) = write_fixtures(rig.state_dir(), &paths.binary("hypertk-toplevel"))?;
    let rig_path = rig
        .client_env()
        .into_iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.to_string_lossy().into_owned())
        .unwrap_or_default();
    let env = start_env(
        kind,
        options,
        (&data, &config, &paths.root.join("data")),
        rig.dbus_address(),
        extra_env,
        rig.state_dir(),
        &rig_path,
    )?;
    let mut children = Vec::new();
    let log = rig.state_dir().join(format!("{}-shell.log", kind.name()));
    let program = match kind {
        ShellKind::Qml => {
            if !paths.qml.join("shell.qml").is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("no QML shell in {} (--qml-dir)", paths.qml.display()),
                ));
            }
            find_program("qs", "HYPER_SHELL_QS").ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "qs not found (HYPER_SHELL_QS or PATH)",
                )
            })?
        }
        ShellKind::Rust => {
            let address = rig
                .dbus_address()
                .ok_or_else(|| io::Error::other("the rig runs without a bus"))?;
            let mut writer = rig.command(paths.binary("hypertk-dconf-service"));
            writer.arg("--address").arg(address);
            let writer_log = rig.state_dir().join("dconf-service.log");
            children.push(("hypertk-dconf-service", spawn_logged(writer, &writer_log)?));
            paths.binary("hyper-shell")
        }
    };
    let mut command = rig.command(&program);
    command.envs(env.iter().map(|(k, v)| (k, v)));
    if kind == ShellKind::Qml {
        command.arg("-p").arg(&paths.qml);
    }
    children.push(("shell", spawn_logged(command, &log)?));
    let mut shell = RunningShell { log, children };

    // Up once every output shows the shell's layers.
    let wanted = expected_layers(&options.modules);
    let deadline = Instant::now() + options.timeout;
    loop {
        let layers = rig
            .hyprctl(&["layers", "-j"])
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        let up = rig.outputs().iter().all(|output| {
            wanted
                .iter()
                .all(|namespace| layers_show(&layers, rig.outputs(), output, namespace))
        });
        if up {
            break;
        }
        if let Some((_, child)) = shell.children.iter_mut().find(|(name, _)| *name == "shell")
            && let Some(status) = child.try_wait()?
        {
            return Err(io::Error::other(format!(
                "the {} shell exited ({status}); see {}",
                kind.name(),
                shell.log.display()
            )));
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "the {} shell did not show {wanted:?} on every output; see {}",
                    kind.name(),
                    shell.log.display()
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    Ok(shell)
}

/// Starts the running application (`hypertk-toplevel --app-id org.example.RigRunning`) next to a shell and waits
/// until the compositor lists it.
pub fn start_toplevel(
    rig: &Rig,
    shell: &mut RunningShell,
    paths: &Paths,
    timeout: Duration,
) -> io::Result<()> {
    let mut command = rig.command(paths.binary("hypertk-toplevel"));
    command.args(["--app-id", RUNNING_APP_ID, "--title", "Rig Running"]);
    let log = rig.state_dir().join("toplevel.log");
    shell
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
    rig.hyprctl(&["clients", "-j"])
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

/// An output's reserved area (left, top, right, bottom, in logical px) and scale from `hyprctl monitors -j` (its
/// text; the same plain text search as [`layers_show`]).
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
/// side (the cutout's edge) left out. The same measure as the rig comparison test's.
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

/// When a sequence of samples of the screens counts as settled: a sample is complete (every output shows the
/// shell's layers and the dock's applications) and the samples stayed equal for [`SETTLE_WINDOW`]. Two equal samples
/// alone are not enough: the QML shell can hold a partial layout (the dock without its applications, a smaller
/// frame) for longer than one sampling interval while it starts.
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

    /// Starts over (a later check found the screens changed).
    pub fn reset(&mut self) {
        self.last = None;
        self.since = None;
    }
}

/// One sample of the screens: the layer list, every output's reserved area and its screenshot.
#[derive(PartialEq)]
struct ScreenSample {
    layers: String,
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
    let text = |args: &[&str]| -> io::Result<String> {
        Ok(String::from_utf8_lossy(&rig.hyprctl(args)?.stdout).into_owned())
    };
    let layers = text(&["layers", "-j"])?;
    let monitors = text(&["monitors", "-j"])?;
    let mut reserved = Vec::new();
    let mut frames = Vec::new();
    for output in rig.outputs() {
        reserved.push(monitor_geometry(&monitors, output));
        frames.push(ppm_screenshot(rig, output, probe)?);
    }
    Ok(ScreenSample {
        layers,
        reserved,
        frames,
    })
}

/// Whether a sample shows the complete shell: `wanted` layers on every output and at least `min_tiles` tiles in
/// every output's dock.
fn sample_complete(rig: &Rig, sample: &ScreenSample, wanted: &[&str], min_tiles: usize) -> bool {
    rig.outputs().iter().enumerate().all(|(i, output)| {
        wanted
            .iter()
            .all(|namespace| layers_show(&sample.layers, rig.outputs(), output, namespace))
            && sample.reserved[i].is_some_and(|(reserved, scale)| {
                dock_tiles(&sample.frames[i], reserved, scale).len() >= min_tiles
            })
    })
}

/// Waits until the shell's screens are complete and settled (see [`Settle`]), at most `timeout`, and takes the
/// screenshot of every output into `files` (in the order of the rig's outputs). False: they were not settled in
/// time (the files hold the last state).
fn settled_screenshots(
    rig: &Rig,
    files: &[PathBuf],
    wanted: &[&str],
    min_tiles: usize,
    timeout: Duration,
) -> io::Result<bool> {
    let deadline = Instant::now() + timeout;
    let probe = files
        .first()
        .map(|file| file.with_extension("probe.ppm"))
        .ok_or_else(|| io::Error::other("no outputs"))?;
    let mut settle = Settle::new();
    loop {
        let sample = sample_screens(rig, &probe)?;
        let complete = sample_complete(rig, &sample, wanted, min_tiles);
        let settled = settle.observe(sample, complete, Instant::now());
        let out_of_time = Instant::now() >= deadline;
        if settled || out_of_time {
            for (output, file) in rig.outputs().iter().zip(files) {
                rig.screenshot(Some(output), file)?;
            }
            // Still the same screens after the PNGs: they show the settled state.
            let check = sample_screens(rig, &probe)?;
            let complete = sample_complete(rig, &check, wanted, min_tiles);
            if out_of_time || settle.observe(check, complete, Instant::now()) {
                return Ok(settled);
            }
            settle.reset();
        }
        std::thread::sleep(SAMPLE_INTERVAL);
    }
}

fn rig_options(root: &Path, options: &Options, default_instance: &str) -> RigOptions {
    let mut rig = RigOptions::new(root);
    rig.outputs = if options.outputs.is_empty() {
        default_outputs()
    } else {
        options.outputs.clone()
    };
    rig.instance = options
        .instance
        .clone()
        .unwrap_or_else(|| default_instance.to_owned());
    if let Some(renderer) = &options.renderer {
        rig.renderer = renderer.clone();
    }
    rig
}

/// Runs one shell in a fresh rig and saves what `compare` saves into `dir`.
fn capture_one(
    root: &Path,
    kind: ShellKind,
    options: &Options,
    paths: &Paths,
    dir: &Path,
) -> io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    fs::create_dir_all(dir)?;
    let rig = Rig::start(&rig_options(root, options, "compare"))?;
    // The scenes' fixtures and a private PipeWire, the same for both shells.
    let mut extra_env = Vec::new();
    let pipewire = if options.scenes.is_empty() {
        None
    } else {
        let search = rig
            .client_env()
            .into_iter()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/usr/bin:/bin".to_owned());
        extra_env.extend(crate::scenes::write_scene_fixtures(
            rig.state_dir(),
            root,
            &search,
        )?);
        crate::scenes::PrivatePipewire::start(&rig)?
    };
    if let Some(pipewire) = &pipewire {
        extra_env.push(("PIPEWIRE_REMOTE".to_owned(), pipewire.remote()));
    }
    let mut shell = start_shell(&rig, kind, options, paths, &extra_env)?;
    // The desktop as it starts, then with the running application.
    let mut phases = vec![""];
    if options.toplevel {
        phases.push("-running");
    }
    for phase in phases {
        if !phase.is_empty() {
            start_toplevel(&rig, &mut shell, paths, options.timeout)?;
        }
        // Complete: the shell's layers and, in every dock, the fixture applications (and the running one).
        let files: Vec<PathBuf> = rig
            .outputs()
            .iter()
            .map(|output| dir.join(format!("{output}{phase}.png")))
            .collect();
        let min_tiles = FIXTURE_APPS.len() + usize::from(!phase.is_empty());
        let settled = settled_screenshots(
            &rig,
            &files,
            &expected_layers(&options.modules),
            min_tiles,
            options.timeout,
        )?;
        for file in &files {
            println!(
                "{}{}",
                file.display(),
                if settled {
                    ""
                } else {
                    " (incomplete or still changing)"
                }
            );
        }
    }
    if !options.scenes.is_empty() {
        let mut driver = crate::scenes::Driver::new(&rig, kind, paths, dir, pipewire.as_ref())?;
        let result = driver.run(&options.scenes);
        drop(driver);
        if let Err(error) = result {
            eprintln!("xtask: the {} shell's scenes stopped: {error}", kind.name());
            fs::write(dir.join("scenes-error.txt"), error.to_string())?;
        }
    }
    for (name, args) in [
        ("layers.json", ["layers", "-j"]),
        ("monitors.json", ["monitors", "-j"]),
        ("clients.json", ["clients", "-j"]),
    ] {
        let output = rig.hyprctl(&args)?;
        fs::write(dir.join(name), output.stdout)?;
    }
    let log = shell.log.clone();
    shell.stop();
    let _ = fs::copy(&log, dir.join("shell.log"));
    rig.stop()
}

/// `cargo xtask shell ...` and `cargo xtask compare ...`.
pub fn run_cli(task: &str, args: &[String], root: &Path) -> ExitCode {
    let (kind, rest) = match task {
        "shell" => match args {
            [command, kind, rest @ ..] if command == "start" => match ShellKind::parse(kind) {
                Some(kind) => (Some(kind), rest),
                None => return usage_error(&format!("unknown shell `{kind}` (qml or rust)")),
            },
            _ => return usage_error("`shell start qml|rust`"),
        },
        _ => (None, args),
    };
    let options = match parse_options(rest) {
        Ok(options) if options.rest.is_empty() => options,
        Ok(options) => return usage_error(&format!("unexpected arguments {:?}", options.rest)),
        Err(error) => return usage_error(&error),
    };
    let paths = Paths::new(root, &options);
    if options.build
        && let Err(error) = build(&paths)
    {
        eprintln!("xtask: {error}");
        return ExitCode::FAILURE;
    }
    let result = match kind {
        Some(kind) => start_detached(root, kind, &options, &paths),
        None => compare(root, &options, &paths),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask {task}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("xtask: {message}\n\n{USAGE}");
    ExitCode::from(2)
}

fn start_detached(
    root: &Path,
    kind: ShellKind,
    options: &Options,
    paths: &Paths,
) -> io::Result<()> {
    let instance = format!("shell-{}", kind.name());
    let rig_options = rig_options(root, options, &instance);
    let rig = Rig::start(&rig_options)?;
    let mut shell = start_shell(&rig, kind, options, paths, &[])?;
    if options.toplevel {
        start_toplevel(&rig, &mut shell, paths, options.timeout)?;
    }
    println!(
        "the {} shell runs in the rig `{}` (log {}); outputs {}",
        kind.name(),
        rig_options.instance,
        shell.log.display(),
        rig.outputs().join(", ")
    );
    println!(
        "screenshots: cargo xtask rig screenshot --instance {0} --output NAME FILE; stop: cargo xtask rig stop --instance {0}",
        rig_options.instance
    );
    shell.detach();
    rig.detach();
    Ok(())
}

fn compare(root: &Path, options: &Options, paths: &Paths) -> io::Result<()> {
    let out = options
        .out
        .clone()
        .unwrap_or_else(|| root.join("target").join("compare"));
    for kind in [ShellKind::Qml, ShellKind::Rust] {
        if options.only.is_none_or(|only| only == kind) {
            capture_one(root, kind, options, paths, &out.join(kind.name()))?;
        }
    }
    crate::report::write_report(&out)?;
    println!("{}", out.join("report.txt").display());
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
            "--renderer",
            "vulkan",
            "--instance",
            "x",
            "--qml-dir",
            "q",
            "--hypertk-dir",
            "h",
            "--no-build",
            "--timeout",
            "5",
            "--out",
            "o",
            "--scenes",
            "osd,tray",
            "--only",
            "rust",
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
                modules: "Wallpaper,Shade".to_owned(),
                input: "{}".to_owned(),
                env: vec![("HYPER_SHELL_DEBUG".to_owned(), "1".to_owned())],
                toplevel: false,
                renderer: Some("vulkan".to_owned()),
                instance: Some("x".to_owned()),
                qml_dir: Some(PathBuf::from("q")),
                hypertk_dir: Some(PathBuf::from("h")),
                build: false,
                timeout: Duration::from_secs(5),
                out: Some(PathBuf::from("o")),
                scenes: vec!["osd".to_owned(), "tray".to_owned()],
                only: Some(ShellKind::Rust),
                rest: Vec::new(),
            }
        );
        assert_eq!(parse_options(&[]).unwrap(), Options::default());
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
            &["--scenes", "nothing"],
            &["--only", "both"],
        ] {
            assert!(parse_options(&strings(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_displays_are_written_as_nested_sh_writes_them() {
        assert_eq!(displays_json(&[]), "{}");
        assert_eq!(
            displays_json(&[("HTK-1".to_owned(), 13.3), ("HTK-2".to_owned(), 6.0)]),
            r#"{"HTK-1": {"diagonal": 13.3}, "HTK-2": {"diagonal": 6}}"#
        );
        assert_eq!(json_string("a\"b\\c\n"), r#""a\"b\\c\u000a""#);
    }

    #[test]
    fn both_shells_get_the_same_layout_and_their_own_runtime_variables() {
        let options = Options {
            displays: vec![("HTK-2".to_owned(), 15.6)],
            ..Options::default()
        };
        let data = Path::new("fixture/share");
        let config = Path::new("fixture/etc");
        let qml = shell_env(
            ShellKind::Qml,
            &options,
            data,
            config,
            Some("unix:path=b"),
            Path::new("d"),
        );
        let rust = shell_env(
            ShellKind::Rust,
            &options,
            data,
            config,
            Some("unix:path=b"),
            Path::new("d"),
        );
        let get = |env: &[(String, String)], key: &str| {
            env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        };
        for key in [
            "XDG_DATA_DIRS",
            "XDG_CONFIG_DIRS",
            "XDG_CURRENT_DESKTOP",
            "XDG_SESSION_TYPE",
            "HYPER_SHELL_MODULES",
            "HYPER_SHELL_INPUT",
            "HYPER_SHELL_DISPLAYS",
            "DBUS_SYSTEM_BUS_ADDRESS",
        ] {
            assert!(get(&qml, key).is_some(), "{key}");
            assert_eq!(get(&qml, key), get(&rust, key), "{key}");
        }
        assert_eq!(
            get(&qml, "HYPER_SHELL_MODULES").as_deref(),
            Some("Wallpaper,Notifications,Shade,AppDrawer,Home,Recents,Navigation,Osd,PowerMenu")
        );
        assert_eq!(get(&qml, "QT_QPA_PLATFORM").as_deref(), Some("wayland"));
        assert_eq!(get(&rust, "QT_QPA_PLATFORM"), None);
        assert_eq!(get(&rust, "HYPER_SHELL_DATA_DIR").as_deref(), Some("d"));
        assert_eq!(get(&qml, "HYPER_SHELL_DATA_DIR"), None);
        // HyperDE's settings directory is never given: both read their defaults.
        assert_eq!(get(&qml, "HYPER_SHELL_CONFIG_DIR"), None);
        assert_eq!(get(&rust, "HYPER_SHELL_CONFIG_DIR"), None);
    }

    #[test]
    fn layers_are_found_per_output() {
        // The shape of Hyprland 0.57.2's `layers -j` (src/debug/HyprCtl.cpp).
        let json = r#"{
"HTK-1": {
    "levels": {
        "0": [{"address": "0x1", "x": 0, "y": 0, "w": 1280, "h": 720, "namespace": "hyper-shell:wallpaper", "pid": 7}],
        "2": []
    }
},"HTK-2": {
    "levels": {
        "2": [{"address": "0x2", "x": 1280, "y": 0, "w": 1280, "h": 720, "namespace": "hyper-shell:frame", "pid": 7}]
    }
}}"#;
        let outputs = ["HTK-1".to_owned(), "HTK-2".to_owned()];
        assert!(layers_show(
            json,
            &outputs,
            "HTK-1",
            "hyper-shell:wallpaper"
        ));
        assert!(!layers_show(json, &outputs, "HTK-1", "hyper-shell:frame"));
        assert!(layers_show(json, &outputs, "HTK-2", "hyper-shell:frame"));
        assert!(!layers_show(
            json,
            &outputs,
            "HTK-2",
            "hyper-shell:wallpaper"
        ));
        assert!(!layers_show(json, &outputs, "HTK-3", "hyper-shell:frame"));
        assert!(!layers_show("", &outputs, "HTK-1", "hyper-shell:frame"));
    }

    #[test]
    fn the_expected_layers_follow_the_modules() {
        assert_eq!(
            expected_layers("Wallpaper"),
            ["hyper-shell:frame", "hyper-shell:wallpaper"]
        );
        assert_eq!(
            expected_layers("Shade, Wallpaper"),
            ["hyper-shell:frame", "hyper-shell:wallpaper"]
        );
        assert_eq!(expected_layers("Shade"), ["hyper-shell:frame"]);
    }

    #[test]
    fn fixtures_hold_the_three_apps_the_extra_ones_and_an_empty_config() {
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
        let mut expected: Vec<String> = [
            "org.example.RigBrowser.desktop",
            "org.example.RigFiles.desktop",
            "org.example.RigTerminal.desktop",
        ]
        .map(str::to_owned)
        .to_vec();
        expected.extend(
            (1..=crate::scenes::EXTRA_APPS).map(|n| format!("org.example.RigTool{n:02}.desktop")),
        );
        expected.sort();
        assert_eq!(files, expected);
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
        for (_, tree) in &defaults[1..] {
            assert!(Path::new(tree).starts_with(&state));
            assert_eq!(fs::read_dir(tree).unwrap().count(), 0, "{tree} is empty");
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
        assert_eq!(listing(), crate::scenes::RFKILL_JSON);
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
        assert_eq!(env.len(), 3);
        assert_eq!(
            env[0],
            ("HYPER_SHELL_LEDS_DIR".to_owned(), "mine".to_owned())
        );
        assert!(env.contains(&defaults[0]) && env.contains(&defaults[2]));
        fs::remove_dir_all(&state).unwrap();
    }

    /// What `start_shell` hands to either shell: the safety defaults are in the assembled environment, a variable
    /// the caller gives wins, and neither shell gets the machine's rfkill, LEDs or backlight (the QML shell's
    /// `brightnessctl` included).
    #[test]
    fn a_started_shells_environment_has_the_safety_defaults() {
        let state = test_dir("safety-env").join(std::process::id().to_string());
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).unwrap();
        for kind in [ShellKind::Qml, ShellKind::Rust] {
            let mut options = Options::default();
            options
                .env
                .push(("HYPER_SHELL_LEDS_DIR".to_owned(), "mine".to_owned()));
            let extra = [("HYPER_SHELL_BACKLIGHT_DIR".to_owned(), "theirs".to_owned())];
            let start = |extra: &[(String, String)]| {
                start_env(
                    kind,
                    &options,
                    (
                        Path::new("/data"),
                        Path::new("/config"),
                        Path::new("/hyper-shell/data"),
                    ),
                    None,
                    extra,
                    &state,
                    "/rig/bin:/usr/bin",
                )
                .unwrap()
            };
            let env = start(&extra);
            let value = |name: &str| {
                env.iter()
                    .filter(|(key, _)| key == name)
                    .map(|(_, value)| value.as_str())
                    .collect::<Vec<_>>()
            };
            let rfkill = value("HYPER_SHELL_RFKILL");
            assert_eq!(rfkill.len(), 1, "{kind:?}: one stand-in rfkill");
            assert!(Path::new(rfkill[0]).starts_with(&state), "{kind:?}");
            assert_eq!(value("HYPER_SHELL_LEDS_DIR"), ["mine"], "{kind:?}");
            assert_eq!(value("HYPER_SHELL_BACKLIGHT_DIR"), ["theirs"], "{kind:?}");
            match kind {
                // The QML shell sets the backlight by the name `brightnessctl`: ours is first in `PATH`.
                ShellKind::Qml => {
                    let bin = safety_bin(&state);
                    assert_eq!(
                        value("PATH"),
                        [format!("{}:/rig/bin:/usr/bin", bin.display())],
                        "{kind:?}"
                    );
                    let status = Command::new(bin.join("brightnessctl"))
                        .args(["-q", "-c", "backlight", "set", "80%"])
                        .env_clear()
                        .status()
                        .unwrap();
                    assert_eq!(status.code(), Some(1), "it finds no device");
                    // A scene's own `PATH` (with its own stand-in) is left alone.
                    let scene = [("PATH".to_owned(), "/scene/bin:/usr/bin".to_owned())];
                    let env = start(&scene);
                    let paths: Vec<_> = env.iter().filter(|(key, _)| key == "PATH").collect();
                    assert_eq!(paths.len(), 1);
                    assert_eq!(paths[0].1, "/scene/bin:/usr/bin");
                }
                ShellKind::Rust => assert!(value("PATH").is_empty(), "{kind:?}"),
            }
        }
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
        // The shape of Hyprland 0.57.2's `monitors -j`.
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
        // The failure this guards against: the QML shell's dock without its applications, shown unchanged over one
        // sampling interval while the shell starts.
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
        settle.reset();
        assert!(!settle.observe("clock", true, at(17_500)));
    }

    #[test]
    fn the_rig_keeps_new_top_layers_under_a_fullscreen_window() {
        // docs/NEXT-PORT.md section 8 and the owner's notes, entry 3: HyperDE's hyper-shell sessions set it, so the
        // rig and the compare do before either shell starts.
        assert!(HYPERDE_LAYER_RULES.contains(
            &"hl.config({ layers = { allow_new_top_layers_over_existing_fullscreen = false } })"
        ));
        // The keyboard's order stays.
        assert!(
            HYPERDE_LAYER_RULES
                .iter()
                .any(|rule| rule.contains("^hyper-shell:keyboard$") && rule.contains("order = -1"))
        );
    }

    #[test]
    fn the_rig_binds_hyperdes_keys_to_the_shells_ipc() {
        // HyperDE's base/finish.lua for hyper-shell sessions with the owner's entry 5: a lone Super on its release to
        // `shell toggleHome` (it was `shell drawer`), Super+Space to `shell drawer`.
        let binds = key_binds("'/x/hyper-shell' ipc");
        assert_eq!(binds[0], r#"hl.unbind("Super_L")"#);
        assert_eq!(
            binds[1],
            r#"hl.bind("Super_L", hl.dsp.exec_cmd([==['/x/hyper-shell' ipc shell toggleHome]==]), { release = true, description = "Desktop" })"#
        );
        assert_eq!(binds[2], r#"hl.unbind("SUPER + space")"#);
        assert_eq!(
            binds[3],
            r#"hl.bind("SUPER + space", hl.dsp.exec_cmd([==['/x/hyper-shell' ipc shell drawer]==]), { description = "All apps" })"#
        );
        assert_eq!(sh_quoted(Path::new("/a b/it's")), r"'/a b/it'\''s'");
    }

    #[test]
    fn the_usage_names_both_tasks() {
        assert!(USAGE.contains("shell start qml|rust"));
        assert!(USAGE.contains("compare"));
    }
}
