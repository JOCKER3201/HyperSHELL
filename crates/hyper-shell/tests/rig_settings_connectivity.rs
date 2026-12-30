// hyper-shell, no QML counterpart: the rig test of hyper-settings' connectivity pages (docs/SETTINGS.md sections 5.4,
// 5.9, 5.10, 5.11 and 13.3): Sound, Wi-Fi, Wired, VPN, Hotspot, Proxy, Bluetooth and Printers.
//
// The shell runs in the rig with a fake NetworkManager and a fake bluetoothd on a private bus the shell is given as its
// system bus (`DBUS_SYSTEM_BUS_ADDRESS`; the fakes are hyper-shell's own, the fixture of docs/api/hypertk-svc-network.md
// with its Ethernet device, VPN profiles and hotspot profile), a private PipeWire daemon (`PIPEWIRE_REMOTE`), stand-ins
// for CUPS's programs (`HYPER_SHELL_CUPS_BIN`, `HYPER_SHELL_LPSTAT`) and for rfkill (`HYPER_SHELL_RFKILL`, the safety
// default), all written by the test into its directory. Every page is opened through the shell's IPC (`ipc settings open
// <page>`, or a row to scroll it into view), its screenshot is saved under the test's directory in `target/`, and rows
// of every section are operated with the pointer and keyboard helpers at the places the layout report (`ipc settings
// layout`, `HYPER_SHELL_DEV=1`) gives; the effect is read from what the independent party recorded: the fakes' call
// logs, `pw-dump` for PipeWire, the stand-ins' logs, the test's own settings files (hyper-shell.lua).
//
// Expected values come from the contract (docs/SETTINGS.md), the fakes' fixtures and the interface descriptions they
// are written from, never from the code under test.
//
// Owner: settings-connectivity.

mod common;
mod p2_core_support;
mod tiles_network_support;

#[path = "../src/services/fakes/bluez.rs"]
mod fake_bluez;
#[path = "../src/services/fakes/nm.rs"]
mod fake_nm;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::OwnedObjectPath;
use serde_json::Value;

use fake_bluez::FakeBluez;
use fake_nm::FakeNm;
use tiles_network_support::{Shot, fixture_program, program_log};

/// The user the shell runs as in the rig (a printer job of this user may be cancelled).
const USER: &str = "rigger";

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// What `lpstat -p` prints (the stand-in): the printer that is not the default comes first.
const PRINTERS: &str =
    "printer Photo_Printer is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
printer Office_Laser is idle.  enabled since Mon 21 Dec 2026 10:00:00 AM UTC
system default destination: Office_Laser";

/// What `lpstat -o` prints: one job of the rig's user, on the default printer.
const JOBS: &str =
    "Office_Laser-7           rigger           2048000   Mon 21 Dec 2026 10:05:00 AM UTC";

/// Polls `condition` every 100 ms until it holds or `timeout` passes.
fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `hyperctl ARGS` in the running shell's rig, parsed as JSON (`Null` when it gives none).
fn hyperctl(args: &[&str]) -> Value {
    serde_json::from_str(&common::hyperctl(args)).unwrap_or(Value::Null)
}

/// The shell with its fakes and stand-ins.
struct Rig {
    shell: common::RunningShell,
    dir: PathBuf,
    cups: PathBuf,
    nm: FakeNm,
    bluez: FakeBluez,
    pipewire: Option<p2_core_support::pipewire::Daemon>,
    shots: PathBuf,
    /// The private bus the shell's system bus is (kept alive for the fakes).
    _bus: PrivateBus,
}

impl Rig {
    fn start() -> Rig {
        let dir = common::test_dir("settings-connectivity");
        let cups = dir.join("cups");
        std::fs::create_dir_all(&cups).unwrap();
        fixture_program(
            &cups,
            "lpstat",
            &format!(
                r#"case "$1" in
  -r) echo "scheduler is running" ;;
  -p) cat <<'EOT'
{PRINTERS}
EOT
  ;;
  -o) cat <<'EOT'
{JOBS}
EOT
  ;;
esac
exit 0"#
            ),
        );
        fixture_program(&cups, "lpoptions", "exit 0");
        fixture_program(&cups, "cancel", "exit 0");
        let bus = PrivateBus::start("rigcn").expect("dbus-daemon for the fakes' bus");
        let nm = FakeNm::start(&bus);
        let bluez = FakeBluez::start(&bus);
        let pipewire = p2_core_support::pipewire::Daemon::start(&dir.join("pw"));
        let mut env: Vec<(&str, String)> = vec![
            ("HYPER_SHELL_INPUT", INPUT.to_owned()),
            ("HYPER_SHELL_MODULES", "Settings".to_owned()),
            ("HYPER_SHELL_DEV", "1".to_owned()),
            ("USER", USER.to_owned()),
            ("DBUS_SYSTEM_BUS_ADDRESS", bus.address().to_owned()),
            ("HYPER_SHELL_CUPS_BIN", cups.display().to_string()),
            (
                "HYPER_SHELL_LPSTAT",
                cups.join("lpstat").display().to_string(),
            ),
        ];
        if let Some(daemon) = &pipewire {
            daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
            daemon.set_metadata("default.audio.source", r#"{"name":"test-source"}"#);
            env.push(("PIPEWIRE_REMOTE", daemon.socket().display().to_string()));
        }
        let env: Vec<(&str, &str)> = env
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let shell = common::start_shell_in(&dir, &env, Duration::from_secs(60));
        let shots = dir.join("shots");
        std::fs::create_dir_all(&shots).unwrap();
        Rig {
            shell,
            dir,
            cups,
            nm,
            bluez,
            pipewire,
            shots,
            _bus: bus,
        }
    }

    fn log(&self) -> String {
        self.shell.log_text()
    }

    /// `ipc settings open PAGE`, then waits until the shell says it is the current page and the layout shows it.
    fn open(&self, page: &str) {
        let (code, answer) = common::ipc(&["settings", "open", page]);
        assert_eq!(code, 0, "{page}: {answer}\n{}", self.log());
        assert_eq!(
            answer.trim(),
            "",
            "{page}: the shell did not know the page: {answer}"
        );
        assert!(
            wait_for(Duration::from_secs(15), || common::settings_ipc(&[
                "current"
            ])
            .1
            .trim()
                == page),
            "the current page is not {page}:\n{}",
            self.log()
        );
        assert!(
            wait_for(Duration::from_secs(15), || self.layout()["page"].as_str()
                == Some(page)),
            "the layout does not show {page}:\n{}",
            self.log()
        );
        // The page's rows settle (services answer, lists fill).
        std::thread::sleep(Duration::from_millis(600));
    }

    /// The layout report (`ipc settings layout`, docs/SETTINGS.md section 12.3).
    fn layout(&self) -> Value {
        let (_, text) = common::settings_ipc(&["layout"]);
        let value: Value = serde_json::from_str(text.trim()).unwrap_or(Value::Null);
        match value {
            Value::String(inner) => serde_json::from_str(&inner).unwrap_or(Value::Null),
            other => other,
        }
    }

    /// A row of the layout by id.
    fn row(&self, id: &str) -> Option<Value> {
        self.layout()["rows"]
            .as_array()?
            .iter()
            .find(|row| row["id"].as_str() == Some(id))
            .cloned()
    }

    /// Where the settings window is: its output, the output's logical size, and its origin in the window's output.
    fn window(&self) -> (String, (f64, f64), (f64, f64)) {
        let clients = hyperctl(&["clients", "-j"]);
        let client = clients
            .as_array()
            .and_then(|clients| {
                clients
                    .iter()
                    .find(|c| c["class"].as_str() == Some("hyper-settings"))
            })
            .unwrap_or_else(|| panic!("no hyper-settings client:\n{}", self.log()))
            .clone();
        let monitor_id = client["monitor"].as_i64();
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["id"].as_i64() == monitor_id)
            .expect("the window's monitor");
        let scale = monitor["scale"].as_f64().unwrap_or(1.0);
        let extent = (
            monitor["width"].as_f64().unwrap_or(0.0) / scale,
            monitor["height"].as_f64().unwrap_or(0.0) / scale,
        );
        let at = (
            client["at"][0].as_f64().unwrap_or(0.0) - monitor["x"].as_f64().unwrap_or(0.0),
            client["at"][1].as_f64().unwrap_or(0.0) - monitor["y"].as_f64().unwrap_or(0.0),
        );
        (
            monitor["name"].as_str().unwrap_or("").to_owned(),
            extent,
            at,
        )
    }

    /// Clicks at a window-local point (logical px). The pointer stays on the window afterwards: the compositor's
    /// focus follows it, and a field that was clicked takes the keys that follow only while the window keeps the
    /// keyboard focus (the tiles' `click` moves the pointer off the tiles, out of the window).
    fn click_at(&self, (x, y): (f64, f64)) {
        let (output, extent, origin) = self.window();
        let (x, y) = ((origin.0 + x).round(), (origin.1 + y).round());
        let status = common::rig_command(tiles_network_support::pointer_program())
            .args(["--output", &output, "--extent"])
            .args([extent.0.round().to_string(), extent.1.round().to_string()])
            // A pointer resting on the point would make no motion and the surface no enter: it comes from nearby.
            .args(["wait", "300", "move"])
            .args([
                (x - 4.0).max(0.0).to_string(),
                (y - 4.0).max(0.0).to_string(),
            ])
            .args(["wait", "100", "move", &x.to_string(), &y.to_string()])
            .args(["wait", "300", "click", "wait", "500"])
            .status()
            .expect("hypertk-pointer");
        assert!(status.success(), "hypertk-pointer: {status}");
    }

    /// Clicks the centre of a rectangle of the layout report (`{x, y, width, height}`).
    fn click_rect(&self, rect: &Value) {
        let get = |name: &str| rect[name].as_f64().unwrap_or(0.0);
        self.click_at((
            get("x") + get("width") / 2.0,
            get("y") + get("height") / 2.0,
        ));
    }

    /// Clicks a row of the layout (the row's own rectangle).
    fn click_row(&self, id: &str) {
        let row = self
            .row(id)
            .unwrap_or_else(|| panic!("no row {id} in {}", self.layout()));
        self.click_rect(&row["rect"]);
    }

    /// The screenshot of the window's output, saved as `<name>.png` under the test's directory.
    fn shot(&self, name: &str) {
        let (output, _, _) = self.window();
        let (width, height, rgba) = common::screenshot(&output);
        Shot {
            width,
            height,
            rgba,
        }
        .save(&self.shots.join(format!("{name}.png")));
    }

    /// A page's visit: opens it, checks that the report has rows (or none, for an empty state), saves its picture.
    fn visit(&self, page: &str, rows: &[&str]) {
        self.open(page);
        for row in rows {
            assert!(
                self.row(row).is_some(),
                "{page}: no row {row} in {}\n{}",
                self.layout(),
                self.log()
            );
        }
        self.shot(&page.replace('/', "-"));
    }

    /// Scrolls a row of the page into view (`ipc settings open ROW`) and waits until the report has it.
    fn reveal(&self, page: &str, row: &str) {
        let (code, answer) = common::ipc(&["settings", "open", row]);
        assert_eq!(code, 0, "{row}: {answer}\n{}", self.log());
        assert!(
            wait_for(Duration::from_secs(15), || self.row(row).is_some()),
            "{page}: the row {row} did not come into view: {}\n{}",
            self.layout(),
            self.log()
        );
        // The scroll ends.
        std::thread::sleep(Duration::from_millis(700));
    }

    /// The rectangle of a named part of a row's control.
    fn part(&self, row: &str, part: &str) -> Value {
        let row_value = self
            .row(row)
            .unwrap_or_else(|| panic!("no row {row} in {}", self.layout()));
        let rect = row_value["parts"][part].clone();
        assert!(rect.is_object(), "{row} has no part {part}: {row_value}");
        rect
    }

    /// Clicks the centre of a part of a row (the row is brought into view first).
    fn click_part(&self, page: &str, row: &str, part: &str) {
        self.reveal(page, row);
        let rect = self.part(row, part);
        self.click_rect(&rect);
    }

    /// Types into the focused item of the settings window with `hypertk-keyboard`.
    fn keyboard(&self, steps: &[&str]) {
        let status = common::rig_command(common::hypertk_program(
            "hypertk-keyboard",
            "HYPERTK_KEYBOARD",
        ))
        .args(steps)
        .status()
        .expect("hypertk-keyboard");
        assert!(status.success(), "hypertk-keyboard: {status}");
        std::thread::sleep(Duration::from_millis(300));
    }

    /// The buttons of the open dialog (label and window-local rectangle).
    fn dialog_buttons(&self) -> Vec<(String, Value)> {
        let layout = self.layout();
        layout["dialog_buttons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let label = ["label", "title", "text"]
                    .iter()
                    .find_map(|name| entry[*name].as_str())?;
                let rect = if entry["rect"].is_object() {
                    entry["rect"].clone()
                } else {
                    entry.clone()
                };
                Some((label.to_owned(), rect))
            })
            .collect()
    }

    /// Waits for a dialog with a button of this label.
    fn wait_for_dialog(&self, label: &str) {
        assert!(
            wait_for(Duration::from_secs(10), || self
                .dialog_buttons()
                .iter()
                .any(|(name, _)| name == label)),
            "no dialog with a {label} button: {}\n{}",
            self.layout(),
            self.log()
        );
    }

    /// Clicks the open dialog's button.
    fn click_dialog(&self, label: &str) {
        self.wait_for_dialog(label);
        let rect = self
            .dialog_buttons()
            .into_iter()
            .find(|(name, _)| name == label)
            .map(|(_, rect)| rect)
            .expect("the button");
        self.click_rect(&rect);
        std::thread::sleep(Duration::from_millis(400));
    }

    /// What the test's settings files hold for a key (by its former dconf id), evaluated afresh; `None` while no file
    /// sets it.
    fn setting(&self, path: &str) -> Option<hypertk::gvariant::Variant> {
        common::shell_setting(&self.shell.dir, path)
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn every_connectivity_page_opens_and_one_row_per_section_takes_effect() {
    let rig = Rig::start();
    // `pages` is the settings application's own function: the shell starts the application first.
    assert_eq!(common::ipc(&["settings", "open", ""]).0, 0);
    let (code, pages) = common::settings_app_ipc(&["pages"]);
    assert_eq!(code, 0);
    let pages: Value = serde_json::from_str(pages.trim()).unwrap_or(Value::Null);
    let ids: Vec<&str> = pages
        .as_array()
        .map(|list| list.iter().filter_map(|page| page["id"].as_str()).collect())
        .unwrap_or_default();
    for id in [
        "sound",
        "network/wifi",
        "network/wired",
        "network/vpn",
        "network/mobile",
        "network/hotspot",
        "network/proxy",
        "network/status",
        "bluetooth",
        "printers",
    ] {
        assert!(
            ids.contains(&id),
            "{id} is not among the shell's pages: {ids:?}"
        );
    }

    sound(&rig);
    status_and_mobile(&rig);
    hotspot(&rig);
    wired_and_vpn(&rig);
    proxy(&rig);
    bluetooth(&rig);
    printers(&rig);
    // Last: it switches the Wi-Fi radio off and forgets the connected network.
    wifi(&rig);
    assert!(!rig.log().contains("panicked"), "{}", rig.log());
}

/// Network status: the primary connection is read from NetworkManager, and the preference buttons rank the saved
/// profiles (the Wi-Fi profile 100 and 100, the cable's 10 and 300) through NetworkManager's settings. Mobile: without
/// ModemManager the page opens and says so.
fn status_and_mobile(rig: &Rig) {
    rig.visit(
        "network/status",
        &[
            "network/status/status",
            "network/status/primary",
            "network/status/preference",
        ],
    );
    // The fixture's cable is the primary connection.
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .row("network/status/primary")
            .is_some_and(|row| row
                .to_string()
                .contains("Wired connection 1"))),
        "the primary connection is not shown: {}\n{}",
        rig.layout(),
        rig.log()
    );
    // "Wi-Fi" is the third choice of Auto, Ethernet, Wi-Fi and Cellular.
    let wifi = rig.part("network/status/preference", "segment2");
    rig.click_rect(&wifi);
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Update")
            .iter()
            .any(|call| call.path == fake_nm::profile(1))),
        "the Wi-Fi profile was not ranked: {}\n{}",
        rig.layout(),
        rig.log()
    );
    let settings = rig
        .nm
        .profile_settings(&fake_nm::profile(1))
        .expect("the Wi-Fi profile");
    assert_eq!(
        settings["connection"]["autoconnect-priority"]
            .downcast_ref::<i32>()
            .ok(),
        Some(100)
    );
    rig.shot("network-status-after");
    // No ModemManager on the rig's bus: the page opens and gives its reason.
    rig.open("network/mobile");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .layout()
            .to_string()
            .contains("ModemManager is not running")),
        "the Mobile page does not say why it is empty: {}\n{}",
        rig.layout(),
        rig.log()
    );
    rig.shot("network-mobile");
}

/// `pw-dump`'s `mute` of a node, by name.
fn mute_of(daemon: &p2_core_support::pipewire::Daemon, node: &str) -> Option<bool> {
    daemon
        .props(node)
        .and_then(|props| props.get("mute").and_then(Value::as_bool))
}

/// The first channel's linear volume of a node, by name.
fn linear_of(daemon: &p2_core_support::pipewire::Daemon, node: &str) -> Option<f64> {
    daemon.props(node).and_then(|props| {
        props
            .get("channelVolumes")
            .and_then(Value::as_array)
            .and_then(|volumes| volumes.first().and_then(Value::as_f64))
    })
}

/// Sound: Output (the volume row's mute button and slider), Input (the same), Volume levels (a stream's mute button),
/// Alert sounds (event sounds, a key of the test's hyper-shell.lua).
fn sound(rig: &Rig) {
    let Some(daemon) = &rig.pipewire else {
        println!("skipped: pipewire is not installed");
        rig.visit("sound", &[]);
        return;
    };
    // A playback stream the daemon keeps after the tool ends.
    let created = daemon.tool(
        "pw-cli",
        &[
            "create-node",
            "adapter",
            "{ factory.name=support.null-audio-sink node.name=player-stream media.class=Stream/Output/Audio \
             application.name=Player media.name=Song audio.position=[ FL FR ] object.linger=true }",
        ],
    );
    assert!(
        created.status.success(),
        "pw-cli: {}",
        String::from_utf8_lossy(&created.stderr)
    );
    // The layout reports the rows in view: the window is small, the rest is below the fold.
    rig.visit("sound", &["sound/output-device", "sound/output-volume"]);
    assert_eq!(mute_of(daemon, "test-sink"), Some(false));
    // The mute button is a part of the volume row (there is no separate mute row).
    assert!(rig.row("sound/output-mute").is_none());
    rig.click_part("sound", "sound/output-volume", "mute");
    assert!(
        wait_for(Duration::from_secs(10), || mute_of(daemon, "test-sink")
            == Some(true)),
        "the sink was not muted:\n{}",
        rig.log()
    );
    // The slider's track: a click in its middle sets about half on the cubic scale (0.125 linear).
    rig.click_part("sound", "sound/output-volume", "track");
    assert!(
        wait_for(Duration::from_secs(10), || linear_of(daemon, "test-sink")
            .is_some_and(|value| (0.35..0.65).contains(&value.cbrt()))),
        "the volume did not follow the click: {:?}",
        linear_of(daemon, "test-sink")
    );
    rig.shot("sound-after");
    // Input: the microphone's own volume row.
    rig.reveal("sound", "sound/input-volume");
    rig.click_part("sound", "sound/input-volume", "mute");
    assert!(
        wait_for(Duration::from_secs(10), || mute_of(daemon, "test-source")
            == Some(true)),
        "the source was not muted:\n{}",
        rig.log()
    );
    rig.click_part("sound", "sound/input-volume", "track");
    assert!(
        wait_for(Duration::from_secs(10), || linear_of(daemon, "test-source")
            .is_some_and(|value| (0.35..0.65).contains(&value.cbrt()))),
        "the input volume did not follow the click: {:?}",
        linear_of(daemon, "test-source")
    );
    // Volume levels: the stream's mute button, the right end of its row (a row is 72 dp, the button 40 dp wide in a
    // 20 dp padding). The stream's volume is known a moment after the stream: click until it takes.
    rig.reveal("sound", "sound/streams");
    let list = rig.part("sound/streams", "list");
    let get = |name: &str| list[name].as_f64().unwrap_or(0.0);
    let mute = (get("x") + get("width") - 40.0, get("y") + 36.0);
    let mut muted = false;
    for _ in 0..6 {
        rig.click_at(mute);
        if wait_for(Duration::from_secs(3), || {
            mute_of(daemon, "player-stream") == Some(true)
        }) {
            muted = true;
            break;
        }
    }
    assert!(
        muted,
        "the stream was not muted: {}\n{}",
        rig.layout(),
        rig.log()
    );
    // Alert sounds: event sounds are a key of GNOME's schema, not a service.
    let events = "/org/gnome/desktop/sound/event-sounds";
    rig.reveal("sound", events);
    assert_ne!(
        rig.setting(events),
        Some(hypertk::gvariant::Variant::Boolean(false)),
        "event sounds start on"
    );
    rig.shot("sound-events");
    rig.click_row(events);
    assert!(
        wait_for(Duration::from_secs(10), || rig.setting(events)
            == Some(hypertk::gvariant::Variant::Boolean(false))),
        "event sounds were not written: {:?}\n{}",
        rig.row(events),
        rig.log()
    );
}

/// The arguments of the `n`th call of `member` of the fake NetworkManager as `(profile, device, specific)`.
fn activations(rig: &Rig) -> Vec<(String, String)> {
    rig.nm
        .calls_of("ActivateConnection")
        .iter()
        .map(|call| {
            let (profile, device, _): (OwnedObjectPath, OwnedObjectPath, OwnedObjectPath) =
                call.args();
            (profile.to_string(), device.to_string())
        })
        .collect()
}

/// Wi-Fi: the radio switch (NetworkManager's `WirelessEnabled`), airplane mode (the rfkill stand-in), the scan, a tap
/// on an open network, the hidden network's dialog, forgetting a saved network.
fn wifi(rig: &Rig) {
    rig.visit(
        "network/wifi",
        &[
            "network/wifi/airplane",
            "network/wifi/radio",
            "network/wifi/networks",
        ],
    );
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.count("RequestScan") >= 1),
        "the page did not scan while it showed"
    );
    // The list shows the fixture's networks, and starts at the top of its row (no empty band above it).
    let list = rig.part("network/wifi/networks", "list");
    let row = rig.row("network/wifi/networks").expect("the networks row");
    assert!(
        list["height"].as_f64().unwrap_or(0.0) >= 300.0,
        "six networks: {list}"
    );
    assert!(
        (list["y"].as_f64().unwrap_or(0.0) - row["rect"]["y"].as_f64().unwrap_or(1.0)).abs() < 1.0,
        "the list starts at its row's top: {list} in {row}"
    );
    // A tap on the open network "Café ☕" (the second row: the connected "Home" is first) connects to it.
    let get = |rect: &Value, name: &str| rect[name].as_f64().unwrap_or(0.0);
    rig.click_at((
        get(&list, "x") + get(&list, "width") / 3.0,
        get(&list, "y") + 72.0 + 2.0 + 36.0,
    ));
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .count("AddAndActivateConnection")
            + rig.nm.count("ActivateConnection")
            >= 1),
        "no connection was started: {:?}\n{}",
        rig.nm
            .calls()
            .iter()
            .map(|c| c.member.clone())
            .collect::<Vec<_>>(),
        rig.log()
    );
    // The hidden network: the dialog takes a name, the security (WPA2 Personal is first selected) and a password.
    let adds = rig.nm.count("AddConnection");
    rig.click_part("network/wifi", "network/wifi/hidden", "button");
    rig.wait_for_dialog("Connect");
    rig.keyboard(&["type", "Secret Net"]);
    // Tab walks the six chips of the security choice to the password field.
    for _ in 0..7 {
        rig.keyboard(&["key", "Tab"]);
    }
    rig.keyboard(&["type", "correct horse", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.count("AddConnection")
            == adds + 1),
        "the hidden network was not made: {}\n{}",
        rig.layout(),
        rig.log()
    );
    let (settings,): (fake_nm::SettingsMap,) = rig.nm.calls_of("AddConnection")[adds].args();
    assert_eq!(
        String::try_from(
            settings["802-11-wireless-security"]["psk"]
                .try_clone()
                .unwrap()
        )
        .unwrap(),
        "correct horse"
    );
    assert!(bool::try_from(settings["802-11-wireless"]["hidden"].try_clone().unwrap()).unwrap());
    // Known networks: Forget on the saved "Home" asks first, then deletes the profile.
    rig.reveal("network/wifi", "network/wifi/known");
    let deletes = rig.nm.count("Delete");
    let known = rig.part("network/wifi/known", "list");
    rig.click_at((
        get(&known, "x") + get(&known, "width") - 60.0,
        get(&known, "y") + 36.0,
    ));
    rig.click_dialog("Forget");
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.count("Delete") > deletes),
        "the profile was not deleted: {}\n{}",
        rig.layout(),
        rig.log()
    );
    rig.shot("network-wifi-after");
    // The radio and airplane switches.
    rig.reveal("network/wifi", "network/wifi/airplane");
    rig.click_row("network/wifi/airplane");
    let rfkill = rig.dir.join("safety");
    assert!(
        wait_for(Duration::from_secs(10), || program_log(&rfkill, "rfkill")
            .iter()
            .any(|line| line == "block all")),
        "airplane mode did not reach rfkill: {:?}",
        program_log(&rfkill, "rfkill")
    );
    rig.click_row("network/wifi/radio");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Set")
            .iter()
            .any(|call| {
                let (_, name, _): (String, String, hypertk_dbus::zvariant::OwnedValue) =
                    call.args();
                name == "WirelessEnabled"
            })),
        "the radio was not switched"
    );
}

/// Wired and VPN: the Ethernet card's switch disconnects the device, its settings button opens the profile's dialog,
/// a VPN profile's switch activates it.
fn wired_and_vpn(rig: &Rig) {
    rig.visit("network/wired", &["network/wired/devices"]);
    let list = rig.part("network/wired/devices", "list");
    let get = |name: &str| list[name].as_f64().unwrap_or(0.0);
    // The card under the summary line (a strip with a row's padding): its header row's switch at the right end, the
    // settings button before it.
    let header_y = get("y") + 90.0;
    rig.click_at((get("x") + get("width") - 46.0, header_y));
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.count("Disconnect") == 1),
        "the cable was not disconnected: {}\n{}",
        rig.layout(),
        rig.log()
    );
    assert_eq!(rig.nm.calls_of("Disconnect")[0].path, fake_nm::device(1));
    rig.click_at((get("x") + get("width") - 46.0 - 48.0, header_y));
    rig.wait_for_dialog("Close");
    rig.shot("network-wired-settings");
    rig.click_dialog("Close");
    // Saved configurations: the Ethernet profile's Remove button (the row's right end) asks first, then deletes it.
    rig.reveal("network/wired", "network/wired/profiles");
    let saved = rig.part("network/wired/profiles", "list");
    let get = |name: &str| saved[name].as_f64().unwrap_or(0.0);
    rig.click_at((get("x") + get("width") - 40.0, get("y") + 36.0));
    rig.click_dialog("Remove");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Delete")
            .iter()
            .any(|call| call.path == fake_nm::profile(2))),
        "the wired profile was not deleted: {}\n{}",
        rig.layout(),
        rig.log()
    );
    rig.shot("network-wired-saved");
    rig.visit(
        "network/vpn",
        &["network/vpn/profiles", "network/vpn/import"],
    );
    let list = rig.part("network/vpn/profiles", "list");
    let get = |name: &str| list[name].as_f64().unwrap_or(0.0);
    // "Work VPN" is the first profile: its switch is at the row's right end.
    rig.click_at((get("x") + get("width") - 46.0, get("y") + 36.0));
    assert!(
        wait_for(Duration::from_secs(10), || activations(rig)
            .iter()
            .any(|(profile, _)| *profile == fake_nm::profile(3))),
        "the VPN was not activated: {:?}\n{}",
        activations(rig),
        rig.log()
    );
    // Import: the dialog takes the path of a WireGuard file (the first field has the focus); NetworkManager gets a
    // `wireguard` profile that is not switched on.
    let file = rig.dir.join("rig-tunnel.conf");
    std::fs::write(
        &file,
        "[Interface]\nPrivateKey = YAnz5TF+lXXJte14tji3zlMNq+hd2rYUIgJBgB3fBmk=\nAddress = 10.8.0.2/24\n\
         [Peer]\nPublicKey = xTIBA5rboUvnH4htodjb6e697QjLERt1NAB4mZqp8Dg=\nAllowedIPs = 0.0.0.0/0\n\
         Endpoint = 203.0.113.7:51820\n",
    )
    .unwrap();
    rig.click_part("network/vpn", "network/vpn/import", "button");
    rig.wait_for_dialog("Import");
    rig.keyboard(&["type", &file.display().to_string()]);
    rig.click_dialog("Import");
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.count("AddConnection")
            >= 1),
        "the WireGuard file was not imported: {}\n{}",
        rig.layout(),
        rig.log()
    );
    let (imported,): (fake_nm::SettingsMap,) = rig.nm.calls_of("AddConnection")[0].args();
    assert_eq!(
        String::try_from(imported["connection"]["type"].try_clone().unwrap()).unwrap(),
        "wireguard"
    );
    assert_eq!(
        String::try_from(imported["connection"]["id"].try_clone().unwrap()).unwrap(),
        "rig-tunnel"
    );
    // The profile's Delete button (before the switch) asks first, then deletes it.
    rig.click_at((get("x") + get("width") - 100.0, get("y") + 36.0));
    rig.click_dialog("Delete");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Delete")
            .iter()
            .any(|call| call.path == fake_nm::profile(3))),
        "the VPN profile was not deleted: {}\n{}",
        rig.layout(),
        rig.log()
    );
}

/// Hotspot: the fixture has a hotspot profile; starting it while Wi-Fi is connected asks first, then activates it.
fn hotspot(rig: &Rig) {
    rig.visit(
        "network/hotspot",
        &[
            "network/hotspot/enabled",
            "network/hotspot/name",
            "network/hotspot/password",
            "network/hotspot/open",
            "network/hotspot/band",
            "network/hotspot/channel",
        ],
    );
    let password = rig
        .row("network/hotspot/password")
        .expect("the password row");
    assert_eq!(
        password["value"].as_str(),
        Some("••••"),
        "a secret is never reported: {password}"
    );
    let before = activations(rig).len();
    rig.click_row("network/hotspot/enabled");
    rig.click_dialog("Start");
    assert!(
        wait_for(Duration::from_secs(10), || activations(rig)
            .iter()
            .any(|(profile, device)| *profile == fake_nm::profile(5)
                && *device == fake_nm::device(2))),
        "the hotspot was not started: {:?} (before: {before})\n{}",
        activations(rig),
        rig.log()
    );
    // Typing: the new name is saved, and NetworkManager hears of it with the password it kept.
    let updates = |rig: &Rig| rig.nm.count("Update");
    let before = updates(rig);
    // The keyboard focus is walked to the field with Tab (the first Tab restores the focus into the page, the second
    // reaches the Hotspot row, the third its switch, the fourth the name field); the typed text goes after the old
    // name (Backspace would also take the page back once the field is empty). The next Tab leaves the name (the field
    // saves it) and reaches the password field: its text is saved with Return.
    rig.reveal("network/hotspot", "network/hotspot/enabled");
    rig.keyboard(&[
        "key",
        "Tab",
        "key",
        "Tab",
        "key",
        "Tab",
        "key",
        "Tab",
        "key",
        "End",
        "type",
        "-x",
        "key",
        "Tab",
        "type",
        "a-better-password",
        "key",
        "Return",
    ]);
    assert!(
        wait_for(Duration::from_secs(10), || updates(rig) > before),
        "the new name was not saved: {}\n{}",
        rig.layout(),
        rig.log()
    );
    // The two Updates (the new name and the new password) are looked for among all of them: the fake does not announce
    // an update, so the second one still carries the name the page read before the first.
    let ssid_of = |call: &fake_nm::Recorded| {
        let (settings,): (fake_nm::SettingsMap,) = call.args();
        settings
            .get("802-11-wireless")
            .and_then(|wireless| wireless.get("ssid"))
            .and_then(|ssid| Vec::<u8>::try_from(ssid.try_clone().ok()?).ok())
    };
    let psk_of = |call: &fake_nm::Recorded| {
        let (settings,): (fake_nm::SettingsMap,) = call.args();
        settings
            .get("802-11-wireless-security")
            .and_then(|security| security.get("psk"))
            .and_then(|psk| String::try_from(psk.try_clone().ok()?).ok())
    };
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Update")
            .iter()
            .any(
                |call| ssid_of(call).as_deref() == Some(&b"Hotspot_1234-x"[..])
            )),
        "the new name was in no Update: {:?}",
        rig.nm
            .calls_of("Update")
            .iter()
            .map(ssid_of)
            .collect::<Vec<_>>()
    );
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .nm
            .calls_of("Update")
            .iter()
            .any(|call| psk_of(call).as_deref() == Some("a-better-password"))),
        "the password was in no Update: {:?}",
        rig.nm
            .calls_of("Update")
            .iter()
            .map(psk_of)
            .collect::<Vec<_>>()
    );
    // The band: the second segment is 2.4 GHz, the third 5 GHz.
    let before = updates(rig);
    rig.click_part("network/hotspot", "network/hotspot/band", "segment2");
    assert!(
        wait_for(Duration::from_secs(10), || updates(rig) > before),
        "the band was not saved: {}\n{}",
        rig.layout(),
        rig.log()
    );
    let (banded,): (fake_nm::SettingsMap,) = rig.nm.calls_of("Update").last().unwrap().args();
    assert_eq!(
        String::try_from(banded["802-11-wireless"]["band"].try_clone().unwrap()).unwrap(),
        "a"
    );
    // The code: a dialog with the QR code of the hotspot.
    rig.click_part("network/hotspot", "network/hotspot/code", "button");
    rig.wait_for_dialog("Close");
    rig.shot("network-hotspot-code");
    rig.click_dialog("Close");
    rig.shot("network-hotspot-after");
}

/// Proxy: Manual in the mode group writes `org.gnome.system.proxy mode`, the servers, the authentication and the
/// exceptions are typed and switched.
fn proxy(rig: &Rig) {
    rig.visit("network/proxy", &["/system/proxy/mode"]);
    assert!(
        rig.row("/system/proxy/http/host").is_none(),
        "the servers show only for Manual"
    );
    let manual = rig.part("/system/proxy/mode", "segment2");
    rig.click_rect(&manual);
    let text = |path: &str| {
        rig.setting(path).and_then(|value| match value {
            hypertk::gvariant::Variant::String(text) => Some(text),
            _ => None,
        })
    };
    assert!(
        wait_for(Duration::from_secs(10), || text("/system/proxy/mode")
            .as_deref()
            == Some("manual")),
        "the proxy mode was not written:\n{}",
        rig.log()
    );
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .row("/system/proxy/http/host")
            .is_some()),
        "the servers did not appear: {}",
        rig.layout()
    );
    // Servers: type the HTTP proxy's name into its field.
    // The mode group keeps the focus after its click; Tab walks on to the first field below it.
    rig.keyboard(&["key", "Tab", "type", "proxy.example", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(10), || text("/system/proxy/http/host")
            .as_deref()
            == Some("proxy.example")),
        "the host was not written: {:?}\n{}",
        text("/system/proxy/http/host"),
        rig.log()
    );
    // Authentication: the switch.
    let auth = "/system/proxy/http/use-authentication";
    rig.reveal("network/proxy", auth);
    rig.click_row(auth);
    assert!(
        wait_for(Duration::from_secs(10), || rig.setting(auth)
            == Some(hypertk::gvariant::Variant::Boolean(true))),
        "authentication was not switched on:\n{}",
        rig.log()
    );
    // Exceptions: a new entry in the list.
    let ignore = "/system/proxy/ignore-hosts";
    rig.click_part("network/proxy", ignore, "add");
    rig.keyboard(&["type", "*.internal.example", "key", "Return"]);
    assert!(
        wait_for(Duration::from_secs(10), || rig.setting(ignore).is_some_and(
            |value| value.print(false).contains("*.internal.example")
        )),
        "the exception was not written: {:?}\n{}",
        rig.setting(ignore),
        rig.log()
    );
    rig.shot("network-proxy-after");
}

/// Bluetooth: discovery runs while the page shows; a tap on a nearby device pairs it; the first paired device
/// (connected) is disconnected by a tap and its details open in a dialog with Forget; the adapter's switch writes
/// `Powered`.
fn bluetooth(rig: &Rig) {
    rig.visit(
        "bluetooth",
        &["bluetooth/powered", "bluetooth/alias", "bluetooth/paired"],
    );
    let started = format!("StartDiscovery {}", fake_bluez::HCI0);
    assert!(
        wait_for(Duration::from_secs(10), || rig.bluez.has_call(&started)),
        "discovery did not start while the page showed: {:?}",
        rig.bluez.call_texts()
    );
    // Nearby: the unnamed device of the fixture pairs on a tap.
    rig.reveal("bluetooth", "bluetooth/nearby");
    let nearby = rig.part("bluetooth/nearby", "list");
    let get = |rect: &Value, name: &str| rect[name].as_f64().unwrap_or(0.0);
    rig.click_at((
        get(&nearby, "x") + get(&nearby, "width") / 3.0,
        get(&nearby, "y") + 36.0,
    ));
    let pair = format!("Pair {}", fake_bluez::DEV2);
    assert!(
        wait_for(Duration::from_secs(10), || rig.bluez.has_call(&pair)),
        "the nearby device was not paired: {:?}\n{}",
        rig.bluez.call_texts(),
        rig.log()
    );
    // Paired: the connected devices come first by name, so the device just paired is the first row; it disconnects
    // on a tap on its title, and its info button (the row's right end) opens the details.
    rig.reveal("bluetooth", "bluetooth/paired");
    let paired = rig.part("bluetooth/paired", "list");
    rig.click_at((
        get(&paired, "x") + get(&paired, "width") / 3.0,
        get(&paired, "y") + 36.0,
    ));
    let disconnect = format!("Disconnect {}", fake_bluez::DEV2);
    assert!(
        wait_for(Duration::from_secs(10), || rig.bluez.has_call(&disconnect)),
        "the device was not disconnected: {:?}",
        rig.bluez.call_texts()
    );
    rig.click_at((
        get(&paired, "x") + get(&paired, "width") - 40.0,
        get(&paired, "y") + 36.0,
    ));
    rig.wait_for_dialog("Forget");
    rig.shot("bluetooth-details");
    rig.click_dialog("Close");
    rig.reveal("bluetooth", "bluetooth/powered");
    rig.click_row("bluetooth/powered");
    assert!(
        wait_for(Duration::from_secs(10), || rig
            .bluez
            .call_texts()
            .iter()
            .any(|call| call.starts_with("Set ")
                && call.contains("Powered")
                && call.contains("false"))),
        "the adapter was not switched: {:?}",
        rig.bluez.call_texts()
    );
    rig.shot("bluetooth-after");
}

/// Printers: the radio of the other printer runs `lpoptions -d`; Cancel on the user's own job runs `cancel`; the
/// administration is a note.
fn printers(rig: &Rig) {
    rig.visit("printers", &["printers/list", "printers/admin"]);
    assert!(rig.row("printers/add").is_none(), "no dead button");
    assert!(
        wait_for(Duration::from_secs(10), || {
            rig.layout()["rows"].as_array().is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["id"].as_str() == Some("printers/list")
                        && row["parts"]["list"]["height"].as_f64().unwrap_or(0.0) > 100.0
                })
            })
        }),
        "the printers did not show: {}",
        rig.layout()
    );
    let list = rig.part("printers/list", "list");
    let get = |name: &str| list[name].as_f64().unwrap_or(0.0);
    // Rows: the Photo printer (first), the Office laser (default) with its job. The first printer's radio, at the
    // row's right end.
    rig.click_at((get("x") + get("width") - 40.0, get("y") + 36.0));
    let cups: &Path = &rig.cups;
    assert!(
        wait_for(Duration::from_secs(10), || program_log(cups, "lpoptions")
            .iter()
            .any(|line| line == "-d Photo_Printer")),
        "the default printer was not set: {:?}",
        program_log(cups, "lpoptions")
    );
    // The job row (third: Photo, Office, then Office's job): its Cancel button at the right end.
    rig.click_at((
        get("x") + get("width") - 20.0 - 40.0,
        get("y") + 2.0 * 74.0 + 36.0,
    ));
    assert!(
        wait_for(Duration::from_secs(10), || program_log(cups, "cancel")
            .iter()
            .any(|line| line == "Office_Laser-7")),
        "the job was not cancelled: {:?}\n{}",
        program_log(cups, "cancel"),
        rig.layout()
    );
    rig.shot("printers-after");
}
