// hyper-shell, no QML counterpart: the scenes of `cargo xtask compare` (phases P2 and P3).
//
//! The scenes both shells are driven through, the same way, after the desktop phases of `cargo xtask compare`: the
//! shade with notifications and with every quick settings page, a tile's details, a heads-up notification and the
//! list, the OSD after a volume change on a private PipeWire, the power menu, a tray item in the panel, all apps
//! (open, scrolled, searched), the home grid with a folder open, recents with live thumbnails of fixture clients and
//! the navigation gesture's states; and the owner's changes after P3 (docs/NEXT-PORT.md): home raised by the dock's
//! home button and back (and by the keys HyperDE binds, a lone Super and Super+Space), the tray fading with a shade
//! pulled half way, the navigation gesture's quick swipe (home without the overview, and back), and the gesture band,
//! the cutout's corners and Hyprland's layout on a phone-sized output (`--display NAME=6.5`, a touch input). Each scene
//! runs on each output (the scale 1 one and the scale 1.5 one), through
//! the shells' IPC (`hyper-shell ipc ...` and `qs ipc -p <tree> call ...`, the same targets and functions),
//! `hypertk-pointer`, `hypertk-keyboard` and `notify-send` on the rig's bus; once the screens are quiet the xtask
//! saves every output's screenshot, the layer surfaces and the answers of the scene's state queries under
//! `<out>/<qml|rust>/scenes/`. [`crate::report`] then measures the differences.
//!
//! The fixtures both shells get ([`write_scene_fixtures`]): the stand-in programs of the network tiles
//! (`HYPER_SHELL_NMCLI`, `HYPER_SHELL_RFKILL`, `HYPER_SHELL_TAILSCALE`, from the hyper-shell crate's test fixtures),
//! do-nothing stand-ins for the programs a tile would start (`HYPER_SHELL_LPSTAT`, `HYPER_SHELL_HYPERDE`,
//! `HYPER_SHELL_SUNSET`, `HYPER_SHELL_RECORDER`, `HYPER_SHELL_DMS`), a backlight and an empty LED tree, the dev hooks
//! (`HYPER_SHELL_DEV=1`) and the dry run (`HYPER_SHELL_DEV_DRYRUN=1`, so a tap never runs anything).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use hypertk_xtask::rig::{Rig, find_program};
use serde_json::Value;

use crate::shells::{Frame, Paths, ShellKind, parse_ppm};

/// The scenes, in the order they run.
pub const SCENES: [&str; 16] = [
    "shade-notifications",
    "shade-quick-settings",
    "tile-details",
    "heads-up",
    "notification-list",
    "osd",
    "power-menu",
    "tray",
    "app-drawer",
    "home-folder",
    "recents",
    "navigation",
    "home-button",
    "tray-fade",
    "navigation-quick",
    "phone-band",
];

/// The extra fixture applications (filling all apps so that it scrolls): `Rig Tool 01` to `Rig Tool NN`, in no
/// category the dock's first places want.
pub const EXTRA_APPS: usize = 36;

/// The fixture applications started as clients for recents: (app id, title).
pub const RECENT_CLIENTS: [(&str, &str); 2] = [
    ("org.example.RigBrowser", "Rig Browser"),
    ("org.example.RigFiles", "Rig Files"),
];

/// How long the screens must stay quiet before a scene's screenshots.
const QUIET_FOR: Duration = Duration::from_millis(1200);
/// How long a scene may take to become quiet.
const QUIET_TIMEOUT: Duration = Duration::from_secs(10);
/// Device pixels that may change between two samples of a quiet screen (a text field's caret, the clock's minute).
const QUIET_PIXELS: usize = 260;
/// The sampling interval while waiting for quiet screens.
const QUIET_INTERVAL: Duration = Duration::from_millis(250);

/// The private PipeWire daemon's configuration (HyperTK's docs/api/hypertk-pipewire.md section 7, as the shell's
/// rig tests use it): protocol-native, access, metadata, the adapter, one sink and one source, no device monitors and
/// no session manager.
pub const PIPEWIRE_CONFIG: &str = r#"context.properties = {
    core.daemon = true
    core.name = pipewire-0
}
context.spa-libs = {
    audio.convert.* = audioconvert/libspa-audioconvert
    support.*       = support/libspa-support
}
context.modules = [
    { name = libpipewire-module-protocol-native }
    { name = libpipewire-module-access args = { access.socket = { pipewire-0 = "unrestricted", pipewire-0-manager = "unrestricted" } } }
    { name = libpipewire-module-metadata }
    { name = libpipewire-module-adapter }
    { name = libpipewire-module-link-factory }
]
context.objects = [
    { factory = metadata args = { metadata.name = default } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-sink" node.description = "Test Sink" media.class = "Audio/Sink" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = false position = preserve } } }
    { factory = adapter args = { factory.name = support.null-audio-sink node.name = "test-source" node.description = "Test Source" media.class = "Audio/Source" audio.position = [ FL FR ] adapter.auto-port-config = { mode = dsp monitor = true position = preserve } } }
]
"#;

/// Parses `--scenes`: `all`, `none` or a comma-separated list of [`SCENES`].
pub fn parse_scenes(text: &str) -> Result<Vec<String>, String> {
    match text.trim() {
        "all" => Ok(SCENES.iter().map(|name| (*name).to_owned()).collect()),
        "none" | "" => Ok(Vec::new()),
        list => list
            .split(',')
            .map(str::trim)
            .map(|name| {
                if SCENES.contains(&name) {
                    Ok(name.to_owned())
                } else {
                    Err(format!(
                        "unknown scene `{name}` (one of {})",
                        SCENES.join(", ")
                    ))
                }
            })
            .collect(),
    }
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A stand-in program `name` in `dir`: a few lines of POSIX sh written at run time, as the QML shell's README
/// describes its mocks and the shell's rig tests write theirs; it runs `body` with `$DIR` set.
fn stand_in(dir: &Path, name: &str, body: &str) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nDIR={}\n{body}\n", quoted(dir)))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

/// rfkill's JSON listing of the stand-in (Bluetooth and Wi-Fi, not blocked).
pub const RFKILL_JSON: &str = r#"{"rfkilldevices": [{"id": 0, "type": "bluetooth", "device": "hci0", "soft": "unblocked", "hard": "unblocked"}, {"id": 1, "type": "wlan", "device": "phy0", "soft": "unblocked", "hard": "unblocked"}]}"#;

/// Writes the scenes' fixtures into `<state>/scene-fixture` (beside `fixture/`, which every shell start writes anew)
/// and returns the variables both shells get.
/// `search` is the rig's `PATH`, which the stand-ins' directory goes in front of.
pub fn write_scene_fixtures(
    state_dir: &Path,
    root: &Path,
    search: &str,
) -> io::Result<Vec<(String, String)>> {
    let dir = state_dir.join("scene-fixture");
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    let bin = dir.join("bin");
    fs::create_dir_all(&bin)?;
    let fixtures = root.join("crates/hyper-shell/tests/fixtures/p2-tiles-network");
    for entry in fs::read_dir(fixtures.join("nmcli"))? {
        let entry = entry?;
        fs::copy(entry.path(), bin.join(entry.file_name()))?;
    }
    for name in ["running.json", "stopped.json"] {
        fs::copy(fixtures.join("tailscale").join(name), bin.join(name))?;
    }
    fs::copy(
        fixtures.join("tailscale/stopped.json"),
        bin.join("status.json"),
    )?;
    fs::write(bin.join("rfkill.json"), RFKILL_JSON)?;
    let nmcli = stand_in(
        &bin,
        "nmcli",
        r#"case "$1 $2" in
  "connection edit") cat > /dev/null ;;
  "-s -t") cat "$DIR/secrets.txt" ;;
  "-t -f")
    case "$3" in
      NAME,UUID,*) cat "$DIR/connections.txt" ;;
      connection.id,*) cat "$DIR/modes.txt" ;;
      GENERAL.DEVICE,*) cat "$DIR/devices.txt" ;;
    esac ;;
esac
exit 0"#,
    )?;
    let rfkill = stand_in(
        &bin,
        "rfkill",
        r#"case "$1" in
  -J) cat "$DIR/rfkill.json" ;;
esac
exit 0"#,
    )?;
    let tailscale = stand_in(
        &bin,
        "tailscale",
        r#"case "$1" in
  status) cat "$DIR/status.json" ;;
esac
exit 0"#,
    )?;
    // The QML's Backlight finds its device with brightnessctl and sets it with it (the Rust shell writes the tree
    // named by HYPER_SHELL_BACKLIGHT_DIR directly): a stand-in over the same fixture tree.
    let backlight_device = dir.join("backlight/rig_backlight");
    stand_in(
        &bin,
        "brightnessctl",
        &format!(
            r#"BL={}
case "$*" in
  *info*) v=$(cat "$BL/actual_brightness"); printf 'rig_backlight,backlight,%s,%s%%,100\n' "$v" "$v" ;;
  *set*) for a; do last=$a; done; v=${{last%\%}}; echo "$v" > "$BL/brightness"; echo "$v" > "$BL/actual_brightness" ;;
esac
exit 0"#,
            quoted(&backlight_device)
        ),
    )?;
    let quiet = |name: &str| stand_in(&bin, name, "exit 0");
    let lpstat = quiet("lpstat")?;
    let hyperde = quiet("hyperde")?;
    let sunset = quiet("wlsunset")?;
    let recorder = quiet("wf-recorder")?;
    let dms = quiet("hyper-screenshot")?;
    let cups = dir.join("cups-bin");
    fs::create_dir_all(&cups)?;
    let leds = dir.join("leds");
    fs::create_dir_all(&leds)?;
    let backlight = dir.join("backlight");
    let device = backlight.join("rig_backlight");
    fs::create_dir_all(&device)?;
    for (file, value) in [
        ("max_brightness", "100"),
        ("brightness", "60"),
        ("type", "raw"),
    ] {
        fs::write(device.join(file), format!("{value}\n"))?;
    }
    // The kernel's actual_brightness follows a write of brightness; in the tree it is the same file.
    std::os::unix::fs::symlink("brightness", device.join("actual_brightness"))?;
    let path = |p: &Path| p.display().to_string();
    // The stand-ins come first in PATH too, for programs a shell starts by name (the QML's brightnessctl).
    Ok(vec![
        ("PATH".to_owned(), format!("{}:{search}", bin.display())),
        ("HYPER_SHELL_DEV".to_owned(), "1".to_owned()),
        ("HYPER_SHELL_DEV_DRYRUN".to_owned(), "1".to_owned()),
        ("HYPER_SHELL_NMCLI".to_owned(), path(&nmcli)),
        ("HYPER_SHELL_RFKILL".to_owned(), path(&rfkill)),
        ("HYPER_SHELL_TAILSCALE".to_owned(), path(&tailscale)),
        ("HYPER_SHELL_LPSTAT".to_owned(), path(&lpstat)),
        ("HYPER_SHELL_CUPS_BIN".to_owned(), path(&cups)),
        ("HYPER_SHELL_HYPERDE".to_owned(), path(&hyperde)),
        ("HYPER_SHELL_SUNSET".to_owned(), path(&sunset)),
        ("HYPER_SHELL_RECORDER".to_owned(), path(&recorder)),
        ("HYPER_SHELL_DMS".to_owned(), path(&dms)),
        ("HYPER_SHELL_LEDS_DIR".to_owned(), path(&leds)),
        ("HYPER_SHELL_BACKLIGHT_DIR".to_owned(), path(&backlight)),
    ])
}

/// A private PipeWire daemon for both shells (its socket in the rig's runtime directory), stopped by its PID.
pub struct PrivatePipewire {
    child: Child,
    runtime: PathBuf,
}

impl PrivatePipewire {
    /// Starts the installed `pipewire` with [`PIPEWIRE_CONFIG`]; `None` (and a note) without it.
    pub fn start(rig: &Rig) -> io::Result<Option<PrivatePipewire>> {
        let Some(program) = find_program("pipewire", "HYPERTK_RIG_PIPEWIRE") else {
            eprintln!("xtask: no pipewire in PATH: the OSD scene shows no volume");
            return Ok(None);
        };
        let runtime = rig.runtime_dir().join("pw");
        fs::create_dir_all(&runtime)?;
        let config = rig.state_dir().join("scene-fixture-pipewire");
        fs::create_dir_all(&config)?;
        fs::write(config.join("pw.conf"), PIPEWIRE_CONFIG)?;
        let log = fs::File::create(rig.state_dir().join("pipewire.log"))?;
        let child = Command::new(program)
            .args(["-c", "pw.conf"])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("PIPEWIRE_RUNTIME_DIR", &runtime)
            .env("PIPEWIRE_CONFIG_DIR", &config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()?;
        let daemon = PrivatePipewire { child, runtime };
        let deadline = Instant::now() + Duration::from_secs(10);
        while daemon.node_id("test-sink").is_none() {
            if Instant::now() >= deadline {
                return Err(io::Error::other("the private pipewire made no test-sink"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        daemon.tool(
            "pw-metadata",
            &[
                "-n",
                "default",
                "0",
                "default.audio.sink",
                r#"{ "name": "test-sink" }"#,
                "Spa:String:JSON",
            ],
        );
        daemon.tool(
            "pw-metadata",
            &[
                "-n",
                "default",
                "0",
                "default.audio.source",
                r#"{ "name": "test-source" }"#,
                "Spa:String:JSON",
            ],
        );
        daemon.set_volume(0.4);
        Ok(Some(daemon))
    }

    /// `PIPEWIRE_REMOTE` for the shells: the socket's absolute path.
    pub fn remote(&self) -> String {
        self.runtime.join("pipewire-0").display().to_string()
    }

    /// A PipeWire tool against the daemon (stdout); killed by its PID after 10 s.
    fn tool(&self, name: &str, args: &[&str]) -> String {
        let program = find_program(name, "").unwrap_or_else(|| name.into());
        bounded_output(
            Command::new(program)
                .args(args)
                .env_clear()
                .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                .env("PIPEWIRE_REMOTE", self.remote()),
            Duration::from_secs(10),
        )
    }

    fn node_id(&self, name: &str) -> Option<u64> {
        let dump: Value = serde_json::from_str(&self.tool("pw-dump", &[])).ok()?;
        dump.as_array()?.iter().find_map(|object| {
            (object["info"]["props"]["node.name"].as_str() == Some(name))
                .then(|| object["id"].as_u64())?
        })
    }

    /// Sets the sink's channel volumes (linear) with `pw-cli set-param`.
    pub fn set_volume(&self, linear: f64) {
        if let Some(id) = self.node_id("test-sink") {
            let props = format!("{{ channelVolumes: [ {linear}, {linear} ] }}");
            self.tool("pw-cli", &["set-param", &id.to_string(), "Props", &props]);
        }
    }
}

impl Drop for PrivatePipewire {
    fn drop(&mut self) {
        stop_child(&mut self.child);
    }
}

/// SIGTERM to a child by its PID, SIGKILL after 3 s, reaped.
pub fn stop_child(child: &mut Child) {
    let _ = rustix::process::kill_process(
        rustix::process::Pid::from_child(child),
        rustix::process::Signal::TERM,
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
        }
    }
}

/// Runs a command with its stdout captured, killed by its PID after `limit`; its stdout.
fn bounded_output(command: &mut Command, limit: Duration) -> String {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return String::new();
    };
    let mut stdout = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(stdout) = stdout.as_mut() {
            let _ = io::Read::read_to_string(stdout, &mut text);
        }
        text
    });
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    reader.join().unwrap_or_default()
}

/// An output of the rig as `hyprctl monitors -j` describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub name: String,
    /// The logical size.
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// The monitors of `hyprctl monitors -j`.
pub fn parse_monitors(json: &str) -> Vec<Monitor> {
    let Ok(Value::Array(monitors)) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    monitors
        .iter()
        .filter_map(|monitor| {
            let scale = monitor["scale"].as_f64().filter(|s| *s > 0.0)?;
            Some(Monitor {
                name: monitor["name"].as_str()?.to_owned(),
                width: (monitor["width"].as_f64()? / scale).round(),
                height: (monitor["height"].as_f64()? / scale).round(),
                scale,
            })
        })
        .collect()
}

/// The layer surfaces of `hyprctl layers -j` whose namespace starts with `hyper-shell:`, per output, as text lines
/// `output level namespace x,y wxh` (sorted), the measure of positions and sizes both shells' scenes are compared by.
pub fn shell_layers(json: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let Ok(Value::Object(outputs)) = serde_json::from_str::<Value>(json) else {
        return lines;
    };
    for (output, value) in &outputs {
        let Some(levels) = value["levels"].as_object() else {
            continue;
        };
        for (level, layers) in levels {
            for layer in layers.as_array().into_iter().flatten() {
                let namespace = layer["namespace"].as_str().unwrap_or_default();
                if !namespace.starts_with("hyper-shell:") {
                    continue;
                }
                let n = |key: &str| layer[key].as_i64().unwrap_or(0);
                lines.push(format!(
                    "{output} {level} {namespace} {},{} {}x{}",
                    n("x"),
                    n("y"),
                    n("w"),
                    n("h")
                ));
            }
        }
    }
    lines.sort();
    lines
}

/// The pages of `shade pages`' answer `<current>/<count>`.
pub fn page_count(answer: &str) -> Option<u32> {
    let (_, count) = answer.trim().split_once('/')?;
    count.parse().ok().filter(|count| *count > 0)
}

/// The centre of a `plain_rect` value (`{x, y, width, height}`).
pub fn rect_centre(rect: &Value) -> Option<(f64, f64)> {
    let n = |key: &str| rect[key].as_f64();
    Some((n("x")? + n("width")? / 2.0, n("y")? + n("height")? / 2.0))
}

/// The centre of the dock's home button on `output` (logical px of the output) from `home state`'s dock items: one
/// slot before the dock's first item, a slot being the distance between the first two items along the dock (Dock.qml:
/// the buttons all apps, the overview and home take the slots 0 to 2, item k the slot `k + 3`, each `slot` apart;
/// the dock is vertical when its rectangle is taller than wide). `None` without two items or a rectangle.
pub fn home_button_centre(state: &Value, output: &str) -> Option<(f64, f64)> {
    let dock = &state["dock"][output];
    let rect = &dock["rect"];
    let vertical = rect["height"].as_f64()? > rect["width"].as_f64()?;
    let mut centres: Vec<(f64, f64)> = dock["items"]
        .as_array()?
        .iter()
        .filter_map(|item| rect_centre(&item["rect"]))
        .collect();
    let along = |centre: &(f64, f64)| if vertical { centre.1 } else { centre.0 };
    centres.sort_by(|a, b| along(a).total_cmp(&along(b)));
    let (first, second) = (*centres.first()?, *centres.get(1)?);
    let slot = along(&second) - along(&first);
    let centre = if vertical {
        (first.0, first.1 - slot)
    } else {
        (first.0 - slot, first.1)
    };
    (slot > 0.0).then_some(centre)
}

/// The order a scene's screenshots are taken in: the scene's own output (its name ends in `.<output>`) first, so that
/// a screenshot taken in a hurry (before a timer of the shell fires) shows that output on time.
pub fn capture_order<'a>(scene: &str, outputs: &'a [String]) -> Vec<&'a String> {
    let own = |output: &String| scene.ends_with(&format!(".{output}"));
    outputs
        .iter()
        .filter(|output| own(output))
        .chain(outputs.iter().filter(|output| !own(output)))
        .collect()
}

/// The focused output of `hyprctl monitors -j`.
pub fn focused_output(monitors_json: &str) -> Option<String> {
    let Ok(Value::Array(monitors)) = serde_json::from_str::<Value>(monitors_json) else {
        return None;
    };
    monitors
        .iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
}

/// Whether the desktop is over the windows on `output` in `hyprctl layers -j`: the wallpaper in the overlay layer
/// (level 3; ShellState.qml `desktopRaised`).
pub fn desktop_raised(layers_json: &str, output: &str) -> bool {
    let line = format!("{output} 3 hyper-shell:wallpaper ");
    shell_layers(layers_json)
        .iter()
        .any(|layer| layer.starts_with(&line))
}

/// The logical px the quick swipe rises every 16 ms: 5 px per ms, faster than gesture.js's home fling
/// (`HOME_FLING_SPEED`, 1 dp per ms) at any density up to 5 logical px per dp, at most a tenth of the output's height.
fn quick_swipe_step(height: f64) -> f64 {
    80.0_f64.min((height / 10.0).floor())
}

/// A quick swipe up from the bottom edge as a `navigation replay` recording (`SECONDS bottomswipe>>DATA` lines, the
/// pace of Hyprland's event socket): from 2 px above the bottom centre, [`quick_swipe_step`] up every 16 ms for six
/// steps, then lifted. Never slower than a home fling, so the overview never comes in (gesture.js `showsOverview`,
/// the owner's notes, entry 7): the swipe goes home, and on the raised desktop brings the windows back (entry 8).
pub fn quick_swipe_recording(output: &str, width: f64, height: f64) -> String {
    let step_px = quick_swipe_step(height);
    let mut lines = vec![format!(
        "10.000 bottomswipe>>begin,{output},0,{},{}",
        (width / 2.0).round(),
        (height - 2.0).round()
    )];
    let mut dy = 0.0;
    for step in 1..=6 {
        dy = -step_px * f64::from(step);
        lines.push(format!(
            "{:.3} bottomswipe>>move,{},0,{dy}",
            10.0 + 0.016 * f64::from(step),
            16 * step
        ));
    }
    lines.push(format!("10.112 bottomswipe>>end,112,0,{dy}"));
    lines.join("\n")
}

/// What a scene's text keeps of Hyprland's state (`hyprctl -j`), as text lines both shells' runs are compared by:
/// `monitors` (each output's name, scale, reserved area and active workspace's name), `clients` (each window's class,
/// workspace, position, size and fullscreen mode, sorted) or `workspacerules` (each rule's workspace string, layout
/// and gaps).
pub fn hyprland_lines(query: &str, json: &str) -> Vec<String> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(json) else {
        return vec![format!("(no JSON answer to {query})")];
    };
    let text = |value: &Value| match value {
        Value::Null => "-".to_owned(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    let mut lines: Vec<String> = entries
        .iter()
        .map(|entry| match query {
            "monitors" => format!(
                "{} scale {} reserved {} workspace {}",
                text(&entry["name"]),
                text(&entry["scale"]),
                text(&entry["reserved"]),
                text(&entry["activeWorkspace"]["name"])
            ),
            "clients" => format!(
                "{} workspace {} at {} size {} fullscreen {}",
                text(&entry["class"]),
                text(&entry["workspace"]["name"]),
                text(&entry["at"]),
                text(&entry["size"]),
                text(&entry["fullscreen"])
            ),
            _ => {
                let mut fields: Vec<String> = entry
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(key, value)| format!("{key}={}", text(value)))
                    .collect();
                fields.sort();
                fields.join(" ")
            }
        })
        .collect();
    lines.sort();
    lines
}

/// Whether two frames differ in at most [`QUIET_PIXELS`] pixels (by more than 8/255 in a channel).
pub fn nearly_equal(a: &Frame, b: &Frame) -> bool {
    if a.width != b.width || a.height != b.height {
        return false;
    }
    let mut changed = 0;
    for (pa, pb) in a
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.rgb.as_chunks::<3>().0)
    {
        if pa.iter().zip(pb).any(|(x, y)| x.abs_diff(*y) > 8) {
            changed += 1;
            if changed > QUIET_PIXELS {
                return false;
            }
        }
    }
    true
}

/// Drives one shell through the scenes.
pub struct Driver<'a> {
    rig: &'a Rig,
    kind: ShellKind,
    paths: &'a Paths,
    dir: PathBuf,
    monitors: Vec<Monitor>,
    children: Vec<Child>,
    pipewire: Option<&'a PrivatePipewire>,
    /// Lines of the run's notes (`notes.txt`).
    notes: Vec<String>,
}

impl<'a> Driver<'a> {
    pub fn new(
        rig: &'a Rig,
        kind: ShellKind,
        paths: &'a Paths,
        dir: &Path,
        pipewire: Option<&'a PrivatePipewire>,
    ) -> io::Result<Driver<'a>> {
        let dir = dir.join("scenes");
        fs::create_dir_all(&dir)?;
        let monitors = parse_monitors(&String::from_utf8_lossy(
            &rig.hyprctl(&["monitors", "-j"])?.stdout,
        ));
        Ok(Driver {
            rig,
            kind,
            paths,
            dir,
            monitors,
            children: Vec::new(),
            pipewire,
            notes: Vec::new(),
        })
    }

    fn note(&mut self, text: String) {
        eprintln!("xtask: {} shell: {text}", self.kind.name());
        self.notes.push(text);
    }

    /// An IPC call (`hyper-shell ipc ARGS` or `qs ipc -p TREE call ARGS`): its stdout, trimmed of the final newline.
    pub fn ipc(&self, args: &[&str]) -> String {
        let mut command = match self.kind {
            ShellKind::Rust => {
                let mut command = self.rig.command(self.paths.binary("hyper-shell"));
                command.arg("ipc");
                command
            }
            ShellKind::Qml => {
                let qs = find_program("qs", "HYPER_SHELL_QS").unwrap_or_else(|| "qs".into());
                let mut command = self.rig.command(qs);
                command
                    .arg("ipc")
                    .arg("-p")
                    .arg(&self.paths.qml)
                    .arg("call");
                command
            }
        };
        command.args(args);
        let text = bounded_output(&mut command, Duration::from_secs(10));
        text.strip_suffix('\n').unwrap_or(&text).to_owned()
    }

    fn tool(&self, name: &str, variable: &str, hypertk_binary: bool) -> PathBuf {
        if let Some(path) = std::env::var_os(variable).filter(|path| !path.is_empty()) {
            return PathBuf::from(path);
        }
        if hypertk_binary {
            self.paths.binary(name)
        } else {
            find_program(name, variable).unwrap_or_else(|| name.into())
        }
    }

    fn monitor(&self, output: &str) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| monitor.name == output)
    }

    /// `hypertk-pointer --output OUTPUT --extent W H STEPS...` (logical px of the output).
    pub fn pointer(&self, output: &str, steps: &[String]) {
        let Some(monitor) = self.monitor(output) else {
            return;
        };
        let mut command = self
            .rig
            .command(self.tool("hypertk-pointer", "HYPERTK_POINTER", true));
        command
            .args(["--output", output, "--extent"])
            .arg(monitor.width.to_string())
            .arg(monitor.height.to_string())
            .args(steps);
        bounded_output(&mut command, Duration::from_secs(30));
    }

    /// `hypertk-keyboard STEPS...` into the focused client.
    pub fn keyboard(&self, steps: &[&str]) {
        let mut command = self
            .rig
            .command(self.tool("hypertk-keyboard", "HYPERTK_KEYBOARD", true));
        command.args(steps);
        bounded_output(&mut command, Duration::from_secs(30));
    }

    /// `notify-send ARGS` on the rig's bus.
    pub fn notify(&self, args: &[&str]) {
        let mut command =
            self.rig
                .command(self.tool("notify-send", "HYPERTK_RIG_NOTIFY_SEND", false));
        command.args(args);
        bounded_output(&mut command, Duration::from_secs(10));
    }

    /// Focuses an output: the pointer rests in its middle (the compositor focuses the monitor under the pointer), then
    /// leaves for the frame's bottom left corner band, where nothing reacts to hover and the cursor covers no text.
    pub fn focus(&self, output: &str) {
        let Some(monitor) = self.monitor(output) else {
            return;
        };
        let (x, y) = (
            (monitor.width / 2.0).round(),
            (monitor.height / 2.0).round(),
        );
        self.pointer(
            output,
            &strings(&[
                "wait",
                "200",
                "move",
                &(x - 3.0).to_string(),
                &y.to_string(),
                "wait",
                "80",
                "move",
                &x.to_string(),
                &y.to_string(),
                "wait",
                "200",
                "move",
                "2",
                &(monitor.height - 2.0).to_string(),
                "wait",
                "200",
            ]),
        );
    }

    /// Starts a fixture client (`hypertk-toplevel --app-id ID --title TITLE`) and waits until the compositor lists it.
    pub fn start_client(&mut self, app_id: &str, title: &str) -> io::Result<()> {
        let log = fs::File::create(self.rig.state_dir().join(format!("{app_id}.log")))?;
        let child = self
            .rig
            .command(self.paths.binary("hypertk-toplevel"))
            .args(["--app-id", app_id, "--title", title])
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        self.children.push(child);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let clients = self.rig.hyprctl(&["clients", "-j"])?;
            if String::from_utf8_lossy(&clients.stdout).contains(app_id) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other(format!("{app_id} did not map")));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Starts the fixture tray item (this xtask's `fixture-tray-item`) on the rig's bus.
    pub fn start_tray_item(&mut self) -> io::Result<()> {
        let exe = std::env::current_exe()?;
        let log = fs::File::create(self.rig.state_dir().join("tray-item.log"))?;
        let child = self
            .rig
            .command(exe)
            .arg("fixture-tray-item")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .spawn()?;
        self.children.push(child);
        Ok(())
    }

    fn frames(&self, probe: &Path) -> io::Result<Vec<Frame>> {
        let grim = find_program("grim", "HYPERTK_RIG_GRIM")
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "grim not found"))?;
        let mut frames = Vec::new();
        for output in self.rig.outputs() {
            let result = self
                .rig
                .command(&grim)
                .args(["-t", "ppm", "-o", output])
                .arg(probe)
                .stdin(Stdio::null())
                .output()?;
            if !result.status.success() {
                return Err(io::Error::other("grim failed"));
            }
            let bytes = fs::read(probe)?;
            let _ = fs::remove_file(probe);
            frames.push(parse_ppm(&bytes).ok_or_else(|| io::Error::other("no PPM"))?);
        }
        Ok(frames)
    }

    /// Waits until every output stayed nearly unchanged for [`QUIET_FOR`] (at most [`QUIET_TIMEOUT`]); false when it
    /// never did.
    pub fn wait_quiet(&self) -> io::Result<bool> {
        let probe = self.dir.join("quiet.probe.ppm");
        let deadline = Instant::now() + QUIET_TIMEOUT;
        let mut last = self.frames(&probe)?;
        let mut since = Instant::now();
        loop {
            std::thread::sleep(QUIET_INTERVAL);
            let frames = self.frames(&probe)?;
            let quiet = frames.len() == last.len()
                && frames.iter().zip(&last).all(|(a, b)| nearly_equal(a, b));
            if !quiet {
                since = Instant::now();
            }
            last = frames;
            if since.elapsed() >= QUIET_FOR {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
        }
    }

    /// Saves a scene: waits for quiet screens unless `quiet` is false, then every output's screenshot
    /// (`<scene>.<output>.png`), the shell's layer surfaces and the answers of `queries` (`<scene>.txt`).
    pub fn capture(&mut self, scene: &str, queries: &[&[&str]], quiet: bool) -> io::Result<()> {
        self.capture_with_hyprland(scene, queries, &[], quiet)
    }

    /// [`Driver::capture`], and Hyprland's state for each of `hyprland` (`monitors`, `clients`, `workspacerules`:
    /// [`hyprland_lines`]) in the scene's text.
    pub fn capture_with_hyprland(
        &mut self,
        scene: &str,
        queries: &[&[&str]],
        hyprland: &[&str],
        quiet: bool,
    ) -> io::Result<()> {
        let settled = if quiet { self.wait_quiet()? } else { true };
        for output in capture_order(scene, self.rig.outputs()) {
            self.rig.screenshot(
                Some(output),
                &self.dir.join(format!("{scene}.{output}.png")),
            )?;
        }
        let mut text = String::new();
        if !settled {
            text.push_str("# the screens did not become quiet within 10 s\n");
        }
        let layers =
            String::from_utf8_lossy(&self.rig.hyprctl(&["layers", "-j"])?.stdout).into_owned();
        text.push_str("## layers\n");
        for line in shell_layers(&layers) {
            text.push_str(&line);
            text.push('\n');
        }
        for query in queries {
            text.push_str(&format!("## {}\n{}\n", query.join(" "), self.ipc(query)));
        }
        for query in hyprland {
            let json =
                String::from_utf8_lossy(&self.rig.hyprctl(&[query, "-j"])?.stdout).into_owned();
            text.push_str(&format!("## hyprctl {query}\n"));
            for line in hyprland_lines(query, &json) {
                text.push_str(&line);
                text.push('\n');
            }
        }
        fs::write(self.dir.join(format!("{scene}.txt")), text)?;
        println!(
            "{}{}",
            self.dir.join(format!("{scene}.*")).display(),
            if settled { "" } else { " (still changing)" }
        );
        Ok(())
    }

    /// Closes what a scene opened, home included (on every output whose desktop is raised over the windows: focused,
    /// then `shell toggleHome`, which acts on the focused output; the focus goes back to the output that had it), and
    /// waits for quiet screens. Regression (integration-shell): home stayed raised after the home grid's scene when
    /// its running application had the focus already (focusing it again sends Hyprland no `activewindowv2`) or was on
    /// another output, so the next scenes started at home and the home button's first click brought the windows back.
    fn reset(&self) -> io::Result<()> {
        self.ipc(&["shell", "close"]);
        self.ipc(&["shade", "close"]);
        let monitors =
            String::from_utf8_lossy(&self.rig.hyprctl(&["monitors", "-j"])?.stdout).into_owned();
        let layers =
            String::from_utf8_lossy(&self.rig.hyprctl(&["layers", "-j"])?.stdout).into_owned();
        let focused = focused_output(&monitors);
        let raised: Vec<String> = self
            .rig
            .outputs()
            .iter()
            .filter(|output| desktop_raised(&layers, output))
            .cloned()
            .collect();
        for output in &raised {
            if focused.as_deref() != Some(output.as_str()) {
                self.focus(output);
            }
            self.ipc(&["shell", "toggleHome"]);
            std::thread::sleep(Duration::from_millis(400));
        }
        if let Some(focused) = &focused
            && raised.iter().any(|output| output != focused)
        {
            self.focus(focused);
        }
        std::thread::sleep(Duration::from_millis(300));
        self.wait_quiet().map(|_| ())
    }

    /// Runs the `scenes` on every output.
    pub fn run(&mut self, scenes: &[String]) -> io::Result<()> {
        let outputs: Vec<String> = self.rig.outputs().to_vec();
        let wants = |name: &str| scenes.iter().any(|scene| scene == name);
        if wants("tray") || wants("tray-fade") {
            self.start_tray_item()?;
        }
        for output in &outputs {
            let o = output.as_str();
            self.focus(o);
            self.reset()?;
            if wants("shade-notifications") {
                self.ipc(&["shade", "openOn", o, "notifications"]);
                self.capture(
                    &format!("shade-notifications.{o}"),
                    &[&["shade", "status"]],
                    true,
                )?;
                self.reset()?;
            }
            if wants("shade-quick-settings") {
                self.ipc(&["shade", "openOn", o, "quickSettings"]);
                self.wait_quiet()?;
                let count = page_count(&self.ipc(&["shade", "pages"])).unwrap_or(1);
                for page in 1..=count {
                    self.ipc(&["shade", "page", &page.to_string()]);
                    self.capture(
                        &format!("shade-qs-page{page}.{o}"),
                        &[
                            &["shade", "status"],
                            &["shade", "pages"],
                            &["shade", "qsTiles"],
                            &["shade", "qsLayout"],
                        ],
                        true,
                    )?;
                }
                self.reset()?;
            }
            if wants("tile-details") {
                self.ipc(&["shade", "openOn", o, "quickSettings"]);
                self.wait_quiet()?;
                self.ipc(&["shade", "details", "wifi"]);
                self.capture(
                    &format!("tile-details-wifi.{o}"),
                    &[&["shade", "status"]],
                    true,
                )?;
                self.reset()?;
            }
            if wants("heads-up") {
                self.notify(&[
                    "-a",
                    "RigApp",
                    "-u",
                    "critical",
                    "Rig title",
                    "A body line for the comparison",
                ]);
                self.capture(
                    &format!("heads-up.{o}"),
                    &[&["notifications", "count"]],
                    true,
                )?;
            }
            if wants("notification-list") {
                self.notify(&[
                    "-a",
                    "RigOther",
                    "-u",
                    "low",
                    "Another title",
                    "Low urgency, kept in the list",
                ]);
                std::thread::sleep(Duration::from_millis(500));
                self.ipc(&["shade", "openOn", o, "notifications"]);
                self.capture(
                    &format!("notification-list.{o}"),
                    &[&["notifications", "count"], &["shade", "status"]],
                    true,
                )?;
                self.ipc(&["notifications", "clear"]);
                self.reset()?;
            } else if wants("heads-up") {
                self.ipc(&["notifications", "clear"]);
                self.reset()?;
            }
            if wants("osd") {
                if let Some(pipewire) = self.pipewire {
                    pipewire.set_volume(0.7);
                    std::thread::sleep(Duration::from_millis(900));
                    self.capture(&format!("osd-volume.{o}"), &[], false)?;
                    std::thread::sleep(Duration::from_millis(3500));
                }
                self.ipc(&["osd", "brightnessUp"]);
                std::thread::sleep(Duration::from_millis(900));
                self.capture(&format!("osd-brightness.{o}"), &[], false)?;
                std::thread::sleep(Duration::from_millis(3500));
                self.reset()?;
            }
            if wants("power-menu") {
                self.ipc(&["shell", "power"]);
                self.capture(&format!("power-menu.{o}"), &[], true)?;
                self.keyboard(&["wait", "200", "key", "Escape", "wait", "200"]);
                self.reset()?;
            }
            if wants("tray") {
                // The panel with the tray item, and the shade's tray buttons.
                self.capture(&format!("tray-panel.{o}"), &[], true)?;
            }
            if wants("app-drawer") {
                self.app_drawer(o)?;
            }
            if wants("home-folder") {
                self.home_folder(o)?;
            }
            if wants("home-button") {
                self.home_button(o)?;
            }
            if wants("tray-fade") {
                self.tray_fade(o)?;
            }
            if wants("phone-band") {
                self.phone_band(o)?;
            }
        }
        if wants("recents") || wants("navigation") || wants("navigation-quick") {
            for (app_id, title) in RECENT_CLIENTS {
                self.start_client(app_id, title)?;
            }
        }
        for output in &outputs {
            let o = output.as_str();
            if wants("recents") {
                self.focus(o);
                self.reset()?;
                self.ipc(&["shell", "recents"]);
                self.capture(&format!("recents.{o}"), &[&["recents", "state"]], true)?;
                self.ipc(&["recents", "key", "escape"]);
                self.reset()?;
            }
            if wants("navigation") {
                self.navigation(o)?;
            }
            if wants("navigation-quick") {
                self.navigation_quick(o)?;
            }
        }
        fs::write(self.dir.join("notes.txt"), self.notes.join("\n"))?;
        Ok(())
    }

    fn app_drawer(&mut self, o: &str) -> io::Result<()> {
        let queries: &[&[&str]] = &[&["appdrawer", "state"]];
        self.ipc(&["appdrawer", "toggle", o]);
        self.capture(&format!("app-drawer.{o}"), queries, true)?;
        if let Some(monitor) = self.monitor(o).cloned() {
            let (x, y) = (
                (monitor.width / 2.0).round(),
                (monitor.height / 2.0).round(),
            );
            self.pointer(
                o,
                &strings(&[
                    "wait",
                    "200",
                    "move",
                    &(x - 3.0).to_string(),
                    &y.to_string(),
                    "wait",
                    "80",
                    "move",
                    &x.to_string(),
                    &y.to_string(),
                    "wait",
                    "200",
                    "scroll",
                    "3",
                    "wait",
                    "600",
                    "move",
                    "2",
                    &(monitor.height - 2.0).to_string(),
                    "wait",
                    "200",
                ]),
            );
            self.capture(&format!("app-drawer-scrolled.{o}"), queries, true)?;
        }
        self.ipc(&["appdrawer", "search", "Rig T"]);
        self.capture(&format!("app-drawer-search.{o}"), queries, true)?;
        self.ipc(&["appdrawer", "key", "escape"]);
        self.ipc(&["appdrawer", "key", "escape"]);
        self.reset()
    }

    fn home_state(&self) -> Value {
        serde_json::from_str(&self.ipc(&["home", "state"])).unwrap_or(Value::Null)
    }

    fn home_folder(&mut self, o: &str) -> io::Result<()> {
        // Home: the desktop raised over the running application. The dock's apps stay (no `home clear`).
        self.ipc(&["shell", "home"]);
        std::thread::sleep(Duration::from_millis(400));
        let a = self.ipc(&["home", "place", o, "org.example.RigFiles", "0", "1"]);
        let b = self.ipc(&["home", "place", o, "org.example.RigTerminal", "2", "1"]);
        let c = self.ipc(&["home", "place", o, "org.example.RigBrowser", "1", "0"]);
        std::thread::sleep(Duration::from_millis(600));
        let centre = |state: &Value, id: &str| {
            state["desktop"][o]["items"]
                .as_array()
                .and_then(|items| items.iter().find(|item| item["id"].as_str() == Some(id)))
                .and_then(|item| rect_centre(&item["rect"]))
        };
        let state = self.home_state();
        self.capture(&format!("home-grid.{o}"), &[&["home", "state"]], true)?;
        let (Some(from), Some(to)) = (centre(&state, &a), centre(&state, &b)) else {
            self.note(format!(
                "home on {o}: the placed apps ({a}, {b}, {c}) are not on the desktop"
            ));
            return self.reset();
        };
        let n = |v: f64| format!("{v:.1}");
        self.ipc(&["home", "longpress", o, &n(from.0), &n(from.1)]);
        std::thread::sleep(Duration::from_millis(450));
        self.ipc(&["home", "move", &n(to.0), &n(to.1), "300"]);
        std::thread::sleep(Duration::from_millis(500));
        let result = self.ipc(&["home", "release"]);
        std::thread::sleep(Duration::from_millis(700));
        let state = self.home_state();
        // The folder on this output's desktop.
        let folder = state["desktop"][o]["items"].as_array().and_then(|items| {
            items
                .iter()
                .find(|item| item["kind"].as_str() == Some("folder"))
                .and_then(|item| item["id"].as_str().map(str::to_owned))
        });
        match folder {
            Some(folder) => {
                let host = self.ipc(&["home", "folder", o, &folder]);
                self.capture(
                    &format!("home-folder-open.{o}"),
                    &[&["home", "state"]],
                    true,
                )?;
                if host != "desktop" {
                    self.note(format!("home on {o}: opening the folder answered {host}"));
                }
                self.ipc(&["home", "closeFolder"]);
            }
            None => self.note(format!("home on {o}: the drop made no folder ({result})")),
        }
        // Home ends when a window takes the focus (ShellState.qml's activewindowv2): the running application's,
        // dispatched (Hyprland's Lua dispatcher, `hl.dsp.focus`), so that both shells leave home the same way.
        let _ = self.rig.hyprctl(&[
            "dispatch",
            &format!(
                "hl.dsp.focus({{ window = \"class:{}\" }})",
                crate::shells::RUNNING_APP_ID
            ),
        ]);
        self.reset()
    }

    /// A click of the pointer at (x, y) of `o` (logical px), approached from 3 px to the left, then the pointer rests
    /// in the frame's bottom left corner band again (as [`Driver::focus`] leaves it).
    fn click(&self, o: &str, monitor: &Monitor, x: f64, y: f64) {
        let n = |v: f64| format!("{v:.1}");
        self.pointer(
            o,
            &[
                "wait".to_owned(),
                "100".to_owned(),
                "move".to_owned(),
                n(x - 3.0),
                n(y),
                "wait".to_owned(),
                "80".to_owned(),
                "move".to_owned(),
                n(x),
                n(y),
                "wait".to_owned(),
                "150".to_owned(),
                "click".to_owned(),
                "wait".to_owned(),
                "100".to_owned(),
                "move".to_owned(),
                "2".to_owned(),
                n(monitor.height - 2.0),
                "wait".to_owned(),
                "100".to_owned(),
            ],
        );
    }

    /// Home by the dock's home button (the owner's notes, entry 1): a click on its third button raises the shell over
    /// the running application (the desktop and the frame in the overlay layer), a second click brings the windows
    /// back; then the keys HyperDE binds for hyper-shell sessions (entry 5, bound in the rig by
    /// [`crate::shells::apply_key_binds`]): a lone Super (`shell toggleHome`) up and back, Super+Space all apps.
    fn home_button(&mut self, o: &str) -> io::Result<()> {
        let Some(monitor) = self.monitor(o).cloned() else {
            return Ok(());
        };
        self.focus(o);
        self.reset()?;
        let state = self.home_state();
        let Some((x, y)) = home_button_centre(&state, o) else {
            self.note(format!(
                "home button on {o}: the dock has fewer than two items"
            ));
            return Ok(());
        };
        self.click(o, &monitor, x, y);
        self.capture(&format!("home-button-up.{o}"), &[], true)?;
        // In the rig a press at the very place of the last one, with no motion since the frame went into the overlay
        // layer, does not reach either shell (docs/NEXT-PORT.md section 4.2): the second click 3 px beside it.
        self.click(o, &monitor, x + 3.0, y + 3.0);
        self.capture(&format!("home-button-back.{o}"), &[], true)?;
        self.keyboard(&["wait", "100", "key", "Super_L", "wait", "200"]);
        self.capture(&format!("home-key-up.{o}"), &[], true)?;
        self.keyboard(&["wait", "100", "key", "Super_L", "wait", "200"]);
        self.capture(&format!("home-key-back.{o}"), &[], true)?;
        self.keyboard(&["wait", "100", "key", "super+space", "wait", "200"]);
        self.capture(&format!("drawer-key.{o}"), &[&["appdrawer", "state"]], true)?;
        self.reset()
    }

    /// The tray fading with the shade (the owner's notes, entry 9): a finger played on the desktop (`appdrawer
    /// drag`, the dev hook) pulls the shade down by half the output's height over 4 s; half way through the panel's
    /// tray is caught part faded (`shadeLayout.js` `trayAlpha` of the expansion), then the shade settles where the
    /// slow lift leaves it (the tray gone when it is all the way open).
    fn tray_fade(&mut self, o: &str) -> io::Result<()> {
        let Some(monitor) = self.monitor(o).cloned() else {
            return Ok(());
        };
        self.focus(o);
        self.reset()?;
        let n = |v: f64| format!("{}", v.round());
        let answer = self.ipc(&[
            "appdrawer",
            "drag",
            o,
            &n(monitor.width / 2.0),
            &n(monitor.height * 0.3),
            "0",
            &n(monitor.height * 0.5),
            "4000",
        ]);
        if answer != "desktop" {
            self.note(format!(
                "tray fade on {o}: the played finger landed on {answer:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(2000));
        self.capture(
            &format!("tray-fade-mid.{o}"),
            &[&["shade", "status"]],
            false,
        )?;
        std::thread::sleep(Duration::from_millis(2600));
        self.capture(&format!("tray-fade-end.{o}"), &[&["shade", "status"]], true)?;
        self.reset()
    }

    /// The phone-sized output (run with `--display NAME=6.5` and a touch input): the gesture handle's band on a
    /// frameless screen (entry 11), the cutout's rounded corners (entry 13), Hyprland's monocle layout without gaps
    /// (entries 8 and 12: the shell's workspace rule, the running window's place) and the reserved areas.
    fn phone_band(&mut self, o: &str) -> io::Result<()> {
        self.focus(o);
        self.reset()?;
        self.capture_with_hyprland(
            &format!("phone-band.{o}"),
            &[],
            &["monitors", "clients", "workspacerules"],
            true,
        )
    }

    /// Samples `hyprctl layers` until the desktop is (`raised`) or is not in the overlay layer on `o` (at most 5 s),
    /// then 20 times more: whether the overview's layer (`hyper-shell:recents`) was mapped on `o` meanwhile.
    fn watch_overview(&self, o: &str, raised: bool) -> io::Result<bool> {
        let outputs = self.rig.outputs().to_vec();
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut seen, mut after) = (false, 0);
        while after < 20 {
            let json =
                String::from_utf8_lossy(&self.rig.hyprctl(&["layers", "-j"])?.stdout).into_owned();
            seen |= crate::shells::layers_show(&json, &outputs, o, "hyper-shell:recents");
            let up = desktop_raised(&json, o);
            if up == raised || Instant::now() >= deadline {
                after += 1;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(seen)
    }

    /// The navigation gesture's quick swipe (the owner's notes, entries 7 and 8): a recorded quick swipe up
    /// ([`quick_swipe_recording`], `navigation replay`) goes home with the overview's layer never mapped; a second one
    /// on the raised desktop brings the windows back.
    fn navigation_quick(&mut self, o: &str) -> io::Result<()> {
        let Some(monitor) = self.monitor(o).cloned() else {
            return Ok(());
        };
        self.focus(o);
        self.reset()?;
        self.ipc(&["shell", "close"]);
        let recording = quick_swipe_recording(o, monitor.width, monitor.height);
        let mut answers = Vec::new();
        for (phase, raised) in [("home", true), ("back", false)] {
            answers.push(format!(
                "{phase}: {}",
                self.ipc(&["navigation", "replay", o, &recording])
            ));
            let seen = self.watch_overview(o, raised)?;
            answers.push(format!(
                "{phase}: the overview's layer {}",
                if seen { "was mapped" } else { "never mapped" }
            ));
            self.capture(
                &format!("navigation-quick-{phase}.{o}"),
                &[&["recents", "state"]],
                true,
            )?;
        }
        fs::write(
            self.dir.join(format!("navigation-quick.{o}.answers.txt")),
            answers.join("\n") + "\n",
        )?;
        self.reset()
    }

    /// The navigation gesture's states at the pace gesture.js judges (event times, not the IPC's): the start, 10 px
    /// up (the overview held back: below `MIN_UP_DISTANCE`, so a rest cannot show it either); the pull, up to 128 px at
    /// 0.5 px per ms ([`NAVIGATION_PULL_STEP`] every 16 ms: slower than a home fling at up to 2 px per dp, so the
    /// overview comes in past `MIN_UP_DISTANCE` by its speed, the owner's notes, entry 7), caught 200 ms later, before
    /// the 300 ms stall timer could pause it (the scene's output first, [`capture_order`]); the hold after a rest of 600 ms (paused: the other desks come in); the end.
    /// Regression (integration-shell): the scene waited 250 ms after a first move of 40 px and then moved down to 30 px,
    /// so whether the overview showed depended on whether the screenshots took more than the stall's last 50 ms (it
    /// showed in one shell's run and not in the other's).
    fn navigation(&mut self, o: &str) -> io::Result<()> {
        let Some(monitor) = self.monitor(o).cloned() else {
            return Ok(());
        };
        self.focus(o);
        self.reset()?;
        // A running app in front: the gesture shrinks it.
        self.ipc(&["shell", "close"]);
        let (x, bottom) = ((monitor.width / 2.0).round(), monitor.height - 1.0);
        let mut answers = Vec::new();
        for event in navigation_events(o, x, bottom, NavigationPhase::Start) {
            answers.push(self.ipc(&["navigation", "swipe", &event]));
        }
        std::thread::sleep(Duration::from_millis(250));
        self.capture(&format!("navigation-start.{o}"), &[], false)?;
        for event in navigation_events(o, x, bottom, NavigationPhase::Pull) {
            answers.push(self.ipc(&["navigation", "swipe", &event]));
        }
        // The overview follows the finger with its own motion: 200 ms of it, still before the stall timer (300 ms).
        std::thread::sleep(Duration::from_millis(200));
        self.capture(&format!("navigation-pull.{o}"), &[], false)?;
        // A rest: paused, the other desks come in; the overview is the target.
        std::thread::sleep(Duration::from_millis(600));
        for event in navigation_events(o, x, bottom, NavigationPhase::Hold) {
            answers.push(self.ipc(&["navigation", "swipe", &event]));
        }
        std::thread::sleep(Duration::from_millis(300));
        self.capture(&format!("navigation-hold.{o}"), &[], false)?;
        for event in navigation_events(o, x, bottom, NavigationPhase::End) {
            answers.push(self.ipc(&["navigation", "swipe", &event]));
        }
        self.capture(
            &format!("navigation-end.{o}"),
            &[&["recents", "state"]],
            true,
        )?;
        fs::write(
            self.dir.join(format!("navigation.{o}.answers.txt")),
            answers.join("\n") + "\n",
        )?;
        self.ipc(&["recents", "key", "escape"]);
        self.reset()
    }
}

impl Drop for Driver<'_> {
    fn drop(&mut self) {
        for child in &mut self.children {
            stop_child(child);
        }
    }
}

/// The navigation scene's pull: logical px up every 16 ms (0.5 px per ms).
pub const NAVIGATION_PULL_STEP: f64 = 8.0;
/// The navigation scene's moves of the pull (to 128 px).
const NAVIGATION_PULL_MOVES: u32 = 16;

/// A part of the navigation scene's swipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationPhase {
    Start,
    Pull,
    Hold,
    End,
}

/// The `navigation swipe` events (Hyprland's bottomswipe data: `begin,OUTPUT,TIME,X,Y`, `move,TIME,DX,DY`,
/// `end,TIME,DX,DY`, the moves from the press) of a part of the navigation scene, pressed at (x, bottom).
pub fn navigation_events(output: &str, x: f64, bottom: f64, phase: NavigationPhase) -> Vec<String> {
    let last = NAVIGATION_PULL_MOVES;
    let top = -NAVIGATION_PULL_STEP * f64::from(last);
    match phase {
        NavigationPhase::Start => vec![
            format!("begin,{output},0,{x},{bottom}"),
            "move,16,0,-10".to_owned(),
        ],
        NavigationPhase::Pull => (2..=last)
            .map(|k| format!("move,{},0,{}", 16 * k, -NAVIGATION_PULL_STEP * f64::from(k)))
            .collect(),
        NavigationPhase::Hold => vec![format!("move,{},0,{top}", 16 * last + 600)],
        NavigationPhase::End => vec![format!("end,{},0,{top}", 16 * last + 616)],
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// The extra fixture applications' desktop entries: (id, entry text).
pub fn extra_apps(toplevel: &Path) -> Vec<(String, String)> {
    (1..=EXTRA_APPS)
        .map(|n| {
            let id = format!("org.example.RigTool{n:02}");
            let entry = crate::shells::desktop_entry(
                &id,
                &format!("Rig Tool {n:02}"),
                "Utility;",
                toplevel,
            );
            (id, entry)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_are_parsed() {
        assert_eq!(parse_scenes("all").unwrap().len(), SCENES.len());
        assert!(parse_scenes("none").unwrap().is_empty());
        assert_eq!(parse_scenes("osd, tray").unwrap(), vec!["osd", "tray"]);
        assert!(parse_scenes("osd,frobnicate").is_err());
    }

    #[test]
    fn monitors_are_logical() {
        let json = r#"[{"name": "HTK-1", "width": 1280, "height": 720, "scale": 1.0},
                       {"name": "HTK-2", "width": 1920, "height": 1080, "scale": 1.5}]"#;
        assert_eq!(
            parse_monitors(json),
            vec![
                Monitor {
                    name: "HTK-1".into(),
                    width: 1280.0,
                    height: 720.0,
                    scale: 1.0
                },
                Monitor {
                    name: "HTK-2".into(),
                    width: 1280.0,
                    height: 720.0,
                    scale: 1.5
                },
            ]
        );
        assert!(parse_monitors("not json").is_empty());
    }

    #[test]
    fn only_the_shells_layers_are_listed() {
        let json = r#"{"HTK-1": {"levels": {"3": [
            {"namespace": "hyper-shell:shade", "x": 0, "y": 0, "w": 1280, "h": 720},
            {"namespace": "other", "x": 1, "y": 2, "w": 3, "h": 4}]}}}"#;
        assert_eq!(
            shell_layers(json),
            vec!["HTK-1 3 hyper-shell:shade 0,0 1280x720"]
        );
    }

    #[test]
    fn page_answers_and_rects() {
        assert_eq!(page_count("1/3\n"), Some(3));
        assert_eq!(page_count("quick settings are not shown"), None);
        let rect: Value =
            serde_json::from_str(r#"{"x": 10, "y": 20, "width": 40, "height": 60}"#).unwrap();
        assert_eq!(rect_centre(&rect), Some((30.0, 50.0)));
    }

    #[test]
    fn the_home_button_is_one_slot_before_the_docks_first_item() {
        // A vertical dock on the right (Dock.qml: item k at `(k + 3) × slot` along the dock, home at `2 × slot`), its
        // items listed out of order: 44 px icons, a 56 px slot.
        let state: Value = serde_json::from_str(
            r#"{"dock": {"HTK-1": {"rect": {"x": 1217, "y": 100, "width": 56, "height": 520}, "items": [
                {"id": "b", "rect": {"x": 1223, "y": 330, "width": 44, "height": 44}},
                {"id": "a", "rect": {"x": 1223, "y": 274, "width": 44, "height": 44}}]}}}"#,
        )
        .unwrap();
        assert_eq!(home_button_centre(&state, "HTK-1"), Some((1245.0, 240.0)));
        // A horizontal dock at the bottom.
        let state: Value = serde_json::from_str(
            r#"{"dock": {"HTK-2": {"rect": {"x": 300, "y": 650, "width": 600, "height": 56}, "items": [
                {"rect": {"x": 500, "y": 656, "width": 44, "height": 44}},
                {"rect": {"x": 556, "y": 656, "width": 44, "height": 44}}]}}}"#,
        )
        .unwrap();
        assert_eq!(home_button_centre(&state, "HTK-2"), Some((466.0, 678.0)));
        // One item tells no slot; an unknown output has no dock.
        let state: Value = serde_json::from_str(
            r#"{"dock": {"HTK-1": {"rect": {"x": 0, "y": 0, "width": 56, "height": 500}, "items": [
                {"rect": {"x": 6, "y": 6, "width": 44, "height": 44}}]}}}"#,
        )
        .unwrap();
        assert_eq!(home_button_centre(&state, "HTK-1"), None);
        assert_eq!(home_button_centre(&state, "HTK-9"), None);
    }

    #[test]
    fn home_is_found_in_the_layers_and_the_focused_output_in_the_monitors() {
        let layers = r#"{"HTK-1": {"levels": {"3": [{"namespace": "hyper-shell:wallpaper", "x": 0, "y": 0, "w": 1280, "h": 720}]}},
                         "HTK-2": {"levels": {"0": [{"namespace": "hyper-shell:wallpaper", "x": 1280, "y": 0, "w": 1280, "h": 720}]}}}"#;
        assert!(desktop_raised(layers, "HTK-1"));
        assert!(!desktop_raised(layers, "HTK-2"));
        assert!(!desktop_raised("not json", "HTK-1"));
        let monitors =
            r#"[{"name": "HTK-1", "focused": false}, {"name": "HTK-2", "focused": true}]"#;
        assert_eq!(focused_output(monitors).as_deref(), Some("HTK-2"));
        assert_eq!(focused_output("[]"), None);
    }

    #[test]
    fn a_scenes_own_output_is_taken_first() {
        let outputs = vec!["HTK-1".to_owned(), "HTK-2".to_owned(), "HTK-11".to_owned()];
        assert_eq!(
            capture_order("navigation-pull.HTK-2", &outputs),
            [&outputs[1], &outputs[0], &outputs[2]]
        );
        assert_eq!(
            capture_order("navigation-pull.HTK-1", &outputs),
            [&outputs[0], &outputs[1], &outputs[2]]
        );
        assert_eq!(
            capture_order("tray-panel", &outputs),
            [&outputs[0], &outputs[1], &outputs[2]]
        );
    }

    #[test]
    fn the_navigation_scene_pulls_slower_than_a_home_fling() {
        // gesture.js: HOME_FLING_SPEED 1 dp per ms, MIN_UP_DISTANCE 36 dp, PAUSE_TIMEOUT 300 ms.
        let start = navigation_events("HTK-1", 640.0, 719.0, NavigationPhase::Start);
        assert_eq!(start, ["begin,HTK-1,0,640,719", "move,16,0,-10"]);
        let pull = navigation_events("HTK-1", 640.0, 719.0, NavigationPhase::Pull);
        assert_eq!(pull.len(), 15);
        assert_eq!(pull[0], "move,32,0,-16");
        assert_eq!(pull[14], "move,256,0,-128");
        // 0.5 px per ms: slower than a home fling at up to 2 px per dp; past 36 dp at up to 3.5 px per dp.
        const _: () = assert!(NAVIGATION_PULL_STEP / 16.0 * 2.0 <= 1.0);
        const _: () = assert!(NAVIGATION_PULL_STEP * 16.0 >= 36.0 * 3.5);
        assert_eq!(
            navigation_events("HTK-1", 640.0, 719.0, NavigationPhase::Hold),
            ["move,856,0,-128"]
        );
        assert_eq!(
            navigation_events("HTK-1", 640.0, 719.0, NavigationPhase::End),
            ["end,872,0,-128"]
        );
    }

    #[test]
    fn the_quick_swipe_is_faster_than_a_home_fling() {
        // gesture.js: HOME_FLING_SPEED 1 dp per ms; 5 logical px per ms stays faster up to 5 px per dp.
        assert_eq!(quick_swipe_step(720.0), 72.0);
        assert_eq!(quick_swipe_step(1080.0), 80.0);
        let recording = quick_swipe_recording("HTK-1", 1280.0, 720.0);
        let lines: Vec<&str> = recording.lines().collect();
        assert_eq!(lines.len(), 8);
        assert_eq!(lines[0], "10.000 bottomswipe>>begin,HTK-1,0,640,718");
        assert_eq!(lines[1], "10.016 bottomswipe>>move,16,0,-72");
        assert_eq!(lines[6], "10.096 bottomswipe>>move,96,0,-432");
        assert_eq!(lines[7], "10.112 bottomswipe>>end,112,0,-432");
        for line in &lines[1..7] {
            let data = line.split(">>").nth(1).unwrap();
            let fields: Vec<f64> = data
                .split(',')
                .skip(1)
                .map(|field| field.parse().unwrap())
                .collect();
            assert!(-fields[2] / fields[0] >= 4.5, "{line}");
        }
    }

    #[test]
    fn hyprlands_state_is_kept_as_sorted_lines() {
        let monitors = r#"[{"name": "HTK-1", "scale": 2.0, "reserved": [0, 25, 0, 90],
            "activeWorkspace": {"id": 1, "name": "1"}}]"#;
        assert_eq!(
            hyprland_lines("monitors", monitors),
            vec!["HTK-1 scale 2.0 reserved [0,25,0,90] workspace 1"]
        );
        let clients = r#"[{"class": "b", "workspace": {"name": "2"}, "at": [1, 25], "size": [358, 685], "fullscreen": 0},
            {"class": "a", "workspace": {"name": "1"}, "at": [0, 0], "size": [10, 10], "fullscreen": 2}]"#;
        assert_eq!(
            hyprland_lines("clients", clients),
            vec![
                "a workspace 1 at [0,0] size [10,10] fullscreen 2",
                "b workspace 2 at [1,25] size [358,685] fullscreen 0"
            ]
        );
        let rules =
            r#"[{"workspaceString": "m[HTK-1]", "layout": "monocle", "gapsIn": [0, 0, 0, 0]}]"#;
        assert_eq!(
            hyprland_lines("workspacerules", rules),
            vec!["gapsIn=[0,0,0,0] layout=monocle workspaceString=m[HTK-1]"]
        );
        assert_eq!(
            hyprland_lines("clients", "oops"),
            vec!["(no JSON answer to clients)"]
        );
    }

    #[test]
    fn a_caret_is_quiet_a_new_surface_is_not() {
        let blank = Frame {
            width: 100,
            height: 100,
            rgb: vec![0; 30_000],
        };
        let mut caret = blank.clone();
        for y in 10..30 {
            caret.rgb[(y * 100 + 5) * 3] = 255;
        }
        assert!(nearly_equal(&blank, &caret));
        let mut surface = blank.clone();
        surface.rgb[..3 * 2000].fill(200);
        assert!(!nearly_equal(&blank, &surface));
    }

    #[test]
    fn the_fixtures_name_existing_programs() {
        let dir = crate::shells::test_dir("scene-fixtures");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let env = write_scene_fixtures(&dir, &root, "/usr/bin:/bin").unwrap();
        for (name, value) in &env {
            if name.starts_with("HYPER_SHELL_DEV") {
                assert_eq!(value, "1");
            } else if name == "PATH" {
                assert!(
                    value.ends_with("/scene-fixture/bin:/usr/bin:/bin"),
                    "{value}"
                );
            } else {
                assert!(Path::new(value).exists(), "{name}={value}");
            }
        }
        let backlight = dir.join("scene-fixture/backlight/rig_backlight");
        fs::write(backlight.join("brightness"), "65\n").unwrap();
        assert_eq!(
            fs::read_to_string(backlight.join("actual_brightness")).unwrap(),
            "65\n"
        );
        let listing = fs::read_to_string(dir.join("scene-fixture/bin/connections.txt")).unwrap();
        assert!(!listing.is_empty());
        // Regression (integration): a shell's start writes `fixture/` anew; the scenes' fixtures must survive it.
        crate::shells::write_fixtures(&dir, Path::new("/bin/true")).unwrap();
        for (name, value) in &env {
            if !name.starts_with("HYPER_SHELL_DEV") && name != "PATH" {
                assert!(
                    Path::new(value).exists(),
                    "after a shell's start: {name}={value}"
                );
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_extra_apps_fill_no_dock_place() {
        let apps = extra_apps(Path::new("/bin/true"));
        assert_eq!(apps.len(), EXTRA_APPS);
        for (id, entry) in &apps {
            assert!(entry.contains("Categories=Utility;\n"), "{id}");
            assert!(!entry.contains("WebBrowser") && !entry.contains("FileManager"));
        }
    }
}
