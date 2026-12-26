// hyper-shell, no QML counterpart: what the unit tests of the network tiles share (p2-tiles-network's files): headless
// contexts, the adapters' snapshots as the QML's objects would be, a tile's state as one tuple, fixture programs for the
// stand-in variables (HYPER_SHELL_NMCLI, HYPER_SHELL_RFKILL, HYPER_SHELL_TAILSCALE) and an event loop to run them on.
//
// The fixture programs are written by the tests into their own directory under the target directory (as HyperTK's
// svc-desktop tests write theirs): a few lines of POSIX sh that log their arguments and print a canned answer, the way
// the QML shell's README describes its stand-ins (a mock that prints). They never touch the machine.
//
// Owner: p2-tiles-network.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use std::rc::Rc;

use hypertk::Prop;
use hypertk::core::EventLoop;

use crate::context::{DevHooks, HeadlessOptions, Shell, ShellContext};
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::services::bluetooth::{BluetoothAdapter, BluetoothDevice, BluetoothDeviceState};
use crate::services::network::{DeviceType, NetworkDevice, WifiNetwork, WifiSecurity};
use crate::shade::tiles::qs_tile_def::{DetailsArgs, QsTileDef};

/// A headless context with the default hooks.
pub(crate) fn headless() -> Shell {
    headless_with(|_| {})
}

/// A headless context whose hooks `edit` changes.
pub(crate) fn headless_with(edit: impl FnOnce(&mut DevHooks)) -> Shell {
    let mut hooks = DevHooks::default();
    edit(&mut hooks);
    ShellContext::headless(HeadlessOptions {
        hooks,
        ..HeadlessOptions::default()
    })
}

/// `(secondary, icon, active, available)` of a tile.
pub(crate) fn tile_state(tile: &QsTileDef) -> (String, String, bool, bool) {
    (
        tile.secondary.get(),
        tile.icon.get(),
        tile.active.get(),
        tile.available.get(),
    )
}

/// A Wi-Fi network of a device (Quickshell's `WifiNetwork`).
pub(crate) fn wifi(name: &str, connected: bool) -> WifiNetwork {
    WifiNetwork {
        id: name.bytes().map(|byte| format!("{byte:02x}")).collect(),
        name: name.to_owned(),
        signal_strength: 0.8,
        connected,
        known: connected,
        state_changing: false,
        security: WifiSecurity::Wpa2Psk,
    }
}

/// A connected Wi-Fi network.
pub(crate) fn connected_wifi(name: &str) -> WifiNetwork {
    wifi(name, true)
}

/// A Wi-Fi device seeing `networks`.
pub(crate) fn wifi_device(networks: Vec<WifiNetwork>) -> NetworkDevice {
    NetworkDevice {
        id: "/org/freedesktop/NetworkManager/Devices/2".to_owned(),
        interface: "wlan0".to_owned(),
        kind: DeviceType::Wifi,
        connected: networks.iter().any(|network| network.connected),
        networks,
        scanner_enabled: false,
        ap_capable: true,
    }
}

/// A wired device.
pub(crate) fn wired_device(connected: bool) -> NetworkDevice {
    NetworkDevice {
        id: "/org/freedesktop/NetworkManager/Devices/1".to_owned(),
        interface: "eth0".to_owned(),
        kind: DeviceType::Wired,
        connected,
        ..NetworkDevice::default()
    }
}

/// The default adapter.
pub(crate) fn adapter(enabled: bool) -> BluetoothAdapter {
    BluetoothAdapter {
        id: "/org/bluez/hci0".to_owned(),
        name: "laptop".to_owned(),
        enabled,
        discovering: false,
    }
}

/// A device of the default adapter.
pub(crate) fn bluetooth_device(name: &str, connected: bool) -> BluetoothDevice {
    let address = format!("00:11:22:33:44:{:02X}", name.len());
    BluetoothDevice {
        id: format!("/org/bluez/hci0/dev_{}", address.replace(':', "_")),
        address,
        name: name.to_owned(),
        icon: "audio-headphones".to_owned(),
        connected,
        paired: true,
        bonded: true,
        trusted: true,
        pairing: false,
        state: if connected {
            BluetoothDeviceState::Connected
        } else {
            BluetoothDeviceState::Disconnected
        },
        battery_available: false,
        battery: 0.0,
    }
}

/// What QsDetailsHost gives a details view: the tile, the profile of a 1280 × 720 screen "HEADLESS-1" at 1 px/dp,
/// `maxListHeight` 400.
pub(crate) fn details_args(shell: &Shell, tile: &Rc<QsTileDef>) -> DetailsArgs {
    DetailsArgs {
        shell: shell.clone(),
        tile: tile.clone(),
        profile: ScreenProfile::new(shell, ScreenInfo::fixed("HEADLESS-1", 1280.0, 720.0, 1.0)),
        max_list_height: Prop::new(400.0).read_only(),
    }
}

/// A fresh directory of a test: `<target>/tmp/hyper-shell/tiles-network-<name>-...` (cargo gives unit tests no
/// `CARGO_TARGET_TMPDIR`; the target directory as core/settings/testing.rs finds it, a relative `CARGO_TARGET_DIR`
/// taken from the workspace's root).
pub(crate) fn test_dir(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    let dir = target.join("tmp/hyper-shell").join(format!(
        "tiles-network-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// A single-quoted sh word.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A fixture program `name` in `dir`: it appends its arguments (one line per run, space-joined) to `<dir>/<name>.log`
/// and then runs `body` (sh), which sees the arguments as `$*` and the directory as `$DIR`. Returns its path.
pub(crate) fn fixture_program(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    let script = format!(
        "#!/bin/sh\nDIR={dir}\nprintf '%s\\n' \"$*\" >> {log}\n{body}\n",
        dir = quoted(dir),
        log = quoted(&log),
    );
    std::fs::write(&path, script).expect("the fixture program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    path
}

/// The argument lines a fixture program logged so far.
pub(crate) fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The fixtures directory of these tests.
pub(crate) fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-tiles-network")
}

/// The uuids of the nmcli fixture's profiles (`tests/fixtures/p2-tiles-network/nmcli/connections.txt`, the P0 tests'
/// listing with a hotspot profile added).
pub(crate) const OFFICE_VPN: &str = "0f8c1b2a-1111-4222-8333-000000000002";
pub(crate) const WG_HOME: &str = "0f8c1b2a-1111-4222-8333-000000000003";
pub(crate) const HOTSPOT: &str = "0f8c1b2a-1111-4222-8333-000000000005";

/// A stand-in nmcli in `dir` answering the QML's commands (nmcliOutput's `listCommand`, `modeCommand`,
/// `deviceCommand`, `secretsCommand`) from the fixture's files copied there; `connection up|down uuid U` replaces the
/// listing with `up-U.txt`/`down-U.txt` as NetworkManager's state would change; `connection edit` reads its script
/// from stdin and keeps nothing of it. Returns its path.
pub(crate) fn fixture_nmcli(dir: &Path) -> String {
    for entry in std::fs::read_dir(fixtures().join("nmcli")).expect("the nmcli fixtures") {
        let entry = entry.expect("a fixture");
        std::fs::copy(entry.path(), dir.join(entry.file_name())).expect("a fixture copied");
    }
    fixture_program(
        dir,
        "nmcli",
        r#"case "$1 $2" in
  "connection up") [ -f "$DIR/up-$4.txt" ] && cp "$DIR/up-$4.txt" "$DIR/connections.txt" ;;
  "connection down") [ -f "$DIR/down-$4.txt" ] && cp "$DIR/down-$4.txt" "$DIR/connections.txt" ;;
  "connection edit") cat > /dev/null ;;
  "connection add") echo "Connection 'Hotspot' (0f8c1b2a-1111-4222-8333-000000000005) successfully added." ;;
  "-s -t") cat "$DIR/secrets.txt" ;;
  "-t -f")
    case "$3" in
      NAME,UUID,*) cat "$DIR/connections.txt" ;;
      connection.id,*) cat "$DIR/modes.txt" ;;
      GENERAL.DEVICE,*) cat "$DIR/devices.txt" ;;
    esac ;;
esac
exit 0"#,
    )
    .display()
    .to_string()
}

/// A stand-in tailscale in `dir`: `status --json` prints `status.json` (first `initial`, one of the fixture's
/// `running.json`, `stopped.json`, `needs-login.json`: `tailscale status --json` as the P0 tests have it); `up` makes it
/// running, `down` stopped, `login` running (without printing a login page: nothing is opened). Returns its path.
pub(crate) fn fixture_tailscale(dir: &Path, initial: &str) -> String {
    for name in ["running.json", "stopped.json", "needs-login.json"] {
        std::fs::copy(fixtures().join("tailscale").join(name), dir.join(name))
            .expect("a fixture copied");
    }
    std::fs::copy(
        fixtures().join("tailscale").join(initial),
        dir.join("status.json"),
    )
    .expect("the first status");
    fixture_program(
        dir,
        "tailscale",
        r#"case "$1" in
  status) cat "$DIR/status.json" ;;
  up|login) cp "$DIR/running.json" "$DIR/status.json" ;;
  down) cp "$DIR/stopped.json" "$DIR/status.json" ;;
esac
exit 0"#,
    )
    .display()
    .to_string()
}

/// The event loop of the test's thread (made once per thread; the singletons' processes and timers run on it).
pub(crate) fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

/// Runs the loop until `done` holds, at most 20 s; panics with `what` otherwise.
pub(crate) fn run_until(event_loop: &EventLoop, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        event_loop
            .dispatch(Some(Duration::from_millis(20)))
            .expect("the loop dispatches");
    }
}

/// Runs the loop for `duration` (lets late effects show).
pub(crate) fn run_for(event_loop: &EventLoop, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        event_loop
            .dispatch(Some(Duration::from_millis(10)))
            .expect("the loop dispatches");
    }
}
