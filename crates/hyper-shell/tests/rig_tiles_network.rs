// hyper-shell, no QML counterpart: rig tests of the network tiles (Internet, Wi-Fi, Bluetooth, Airplane mode, Hotspot,
// VPN, Tailscale) and their details (docs/SHELL.md, "P2: tests").
//
// The shell runs in the rig with a fake NetworkManager and a fake bluetoothd on the rig's bus (its system bus;
// tests/tiles_network_support/fake_service.rs) and stand-ins named by HYPER_SHELL_NMCLI, HYPER_SHELL_RFKILL and
// HYPER_SHELL_TAILSCALE (written by the test into its directory). Quick settings show one tile at a time (the
// `quick-settings` layout written through dconf), so its place on screen is the grid's first; each tile's state is
// read from `ipc shade qsTiles` and checked by pixels: the tile found as the pixels that change when its backend's
// state changes, its colours those QsTile.qml gives it with the default theme (baseline.js, dark: an active
// single-target tile filled with `primary`, a two-part tile's icon target `primary` while active and `surfaceBright`
// while not), then a click with `hypertk-pointer` toggles it and the stand-in's log or the fake's calls show what the
// tile did. The details are opened with `ipc shade details <tile>` and checked by their highlighted rows
// (`primaryContainer`, the details rows' look).
//
// Expected values come from the QML files (labels, icons, texts), the fixtures and nmcliOutput's and
// tailscaleStatus' commands (P0), never from the code under test.
//
// Owner: p2-tiles-network.

mod common;
mod tiles_network_support;

use std::path::Path;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input};
use hypertk::gvariant::ToVariant;

use tiles_network_support::fake_service::{self, FakeService, Kind, ov};
use tiles_network_support::{
    Box2, HOTSPOT, Shot, WG_HOME, bands, changed_box, click, count_colour, fixture_nmcli,
    fixture_rfkill, fixture_tailscale, near, program_log, rfkill_listing,
};

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// The modules the tiles need: the shade (with quick settings) over the desktop.
const MODULES: &str = "Wallpaper,Shade";

/// A `#rrggbb` role of the baseline, dark (the default theme).
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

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

/// The shell with its fakes and stand-ins, and where its shade is.
struct Rig {
    shell: common::RunningShell,
    dir: std::path::PathBuf,
    programs: std::path::PathBuf,
    nm: FakeService,
    bluez: FakeService,
    screen: String,
    scale: f64,
    extent: (f64, f64),
    /// The screenshots saved so far (`shot-N-before.png`, `shot-N-after.png` in the test's directory).
    shots: std::cell::Cell<usize>,
    /// The shade's screen's px per dp (hyper-shell-logic's `density`, as the shell's ScreenProfile measures it).
    px_per_dp: f64,
}

impl Rig {
    fn start() -> Rig {
        let dir = common::test_dir("tiles-network");
        let programs = dir.join("programs");
        std::fs::create_dir_all(&programs).unwrap();
        let nmcli = fixture_nmcli(&programs);
        let rfkill = fixture_rfkill(&programs);
        let tailscale = fixture_tailscale(&programs);
        let nm = FakeService::start(Kind::NetworkManager, fake_service::network_manager());
        let bluez = FakeService::start(Kind::Bluez, fake_service::bluez());
        let shell = common::start_shell_in(
            &dir,
            &[
                ("HYPER_SHELL_INPUT", INPUT),
                ("HYPER_SHELL_MODULES", MODULES),
                ("HYPER_SHELL_NMCLI", &nmcli.display().to_string()),
                ("HYPER_SHELL_RFKILL", &rfkill.display().to_string()),
                ("HYPER_SHELL_TAILSCALE", &tailscale.display().to_string()),
            ],
            Duration::from_secs(30),
        );
        let mut rig = Rig {
            shell,
            dir,
            programs,
            nm,
            bluez,
            screen: String::new(),
            scale: 1.0,
            extent: (0.0, 0.0),
            px_per_dp: 1.0,
            shots: std::cell::Cell::new(0),
        };
        rig.open_quick_settings();
        rig
    }

    fn log(&self) -> String {
        self.shell.log_text()
    }

    /// `ipc shade open quickSettings`, then where it opened.
    fn open_quick_settings(&mut self) {
        let (code, _) = common::ipc(&["shade", "open", "quickSettings"]);
        assert_eq!(code, 0);
        let mut status = String::new();
        assert!(
            wait_for(Duration::from_secs(10), || {
                status = common::ipc(&["shade", "status"]).1;
                status.split_whitespace().nth(1) == Some("quickSettings")
            }),
            "the shade did not open on quick settings: {status}\n{}",
            self.log()
        );
        self.screen = status.split_whitespace().next().unwrap().to_owned();
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(self.screen.as_str()))
            .expect("the shade's monitor");
        self.scale = monitor["scale"].as_f64().unwrap_or(1.0);
        let (width, height) = (
            monitor["width"].as_f64().unwrap_or(0.0),
            monitor["height"].as_f64().unwrap_or(0.0),
        );
        self.extent = (width / self.scale, height / self.scale);
        self.px_per_dp = density::measure(&Input {
            mode_width: Some(width),
            mode_height: Some(height),
            mm_width: monitor["physicalWidth"].as_f64(),
            mm_height: monitor["physicalHeight"].as_f64(),
            logical_width: self.extent.0,
            logical_height: self.extent.1,
            scale: Some(self.scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        })
        .px_per_dp;
    }

    /// Quick settings with only `key`, as a large tile (the `quick-settings` key: tile_catalog's layout).
    fn show_only(&self, key: &str) {
        let client = common::dconf_client(&self.dir);
        let layout = format!(r#"{{"version": 1, "tiles": [{{"key": "{key}", "size": "large"}}]}}"#);
        client
            .write(
                "/org/hyperde/shell/quick-settings",
                Some(layout.to_variant()),
            )
            .expect("the layout written");
        let _ = client.sync();
        assert!(
            wait_for(Duration::from_secs(10), || {
                tiles()
                    .first()
                    .is_some_and(|tile| tile[0] == key && !tile[4].contains("library"))
            }),
            "{key} is not the only placed tile: {:?}",
            tiles()
        );
        // The grid lays the new tile out in the next frames.
        std::thread::sleep(Duration::from_millis(500));
    }

    /// The tile's row of `qsTiles` once it equals `expected` (icon, label, secondary, and the flags' first word).
    fn expect_tile(&self, key: &str, expected: [&str; 4]) {
        let mut row = Vec::new();
        let matched = wait_for(Duration::from_secs(15), || {
            row = tiles()
                .into_iter()
                .find(|tile| tile[0] == key)
                .unwrap_or_default();
            row.len() == 5
                && row[1] == expected[0]
                && row[2] == expected[1]
                && row[3] == expected[2]
                && row[4].split_whitespace().next() == Some(expected[3])
        });
        assert!(
            matched,
            "{key}: {row:?}, expected {expected:?}\n{}",
            self.log()
        );
    }

    /// The shade's layer on the shade's output, in the screenshot's (physical) pixels.
    fn shade_box(&self) -> Box2 {
        let monitor = common::monitors()
            .into_iter()
            .find(|monitor| monitor["name"].as_str() == Some(self.screen.as_str()))
            .expect("the shade's monitor");
        let (origin_x, origin_y) = (
            monitor["x"].as_i64().unwrap_or(0) as i32,
            monitor["y"].as_i64().unwrap_or(0) as i32,
        );
        let layer = common::layers()
            .into_iter()
            .find(|layer| layer.output == self.screen && layer.namespace == "hyper-shell:shade")
            .expect("the shade's layer");
        let local = |value: i32, origin: i32| {
            if value >= origin {
                value - origin
            } else {
                value
            }
        };
        let physical = |value: i32| (f64::from(value) * self.scale).round().max(0.0) as u32;
        Box2 {
            x: physical(local(layer.x, origin_x)),
            y: physical(local(layer.y, origin_y)),
            width: physical(layer.w),
            height: physical(layer.h),
        }
    }

    fn shot(&self) -> Shot {
        let (width, height, rgba) = common::screenshot(&self.screen);
        Shot {
            width,
            height,
            rgba,
        }
    }

    /// `dp` in the screenshot's (physical) pixels.
    fn px(&self, dp: f64) -> u32 {
        (dp * self.px_per_dp * self.scale) as u32
    }

    /// A click at a point of the screenshot (physical pixels).
    fn click_at(&self, (x, y): (f64, f64)) {
        // The tile's colour and radius animations (QsTile.qml: 200 and 250 ms) settle first.
        std::thread::sleep(Duration::from_millis(500));
        click(&self.screen, self.extent, (x / self.scale, y / self.scale));
    }

    /// The tile found by the pixels that change while `change` changes its backend's state, once `settled` holds.
    fn tile_box(&self, change: impl FnOnce(), settled: impl Fn() -> bool) -> (Box2, Shot, Shot) {
        let shade = self.shade_box();
        let before = self.shot();
        change();
        assert!(
            wait_for(Duration::from_secs(15), &settled),
            "the backend's change did not reach the tile: {:?}\n{}",
            tiles(),
            self.log()
        );
        std::thread::sleep(Duration::from_millis(600));
        let after = self.shot();
        let index = self.shots.get();
        self.shots.set(index + 1);
        before.save(&self.dir.join(format!("shot-{index}-before.png")));
        after.save(&self.dir.join(format!("shot-{index}-after.png")));
        let found = changed_box(&before, &after, shade).unwrap_or_else(|| {
            panic!(
                "no pixel of the tile changed inside {shade:?} (shots in {})",
                self.dir.display()
            )
        });
        (found, before, after)
    }
}

/// `ipc shade qsTiles`: `key, icon, label, secondary, flags` per tile.
fn tiles() -> Vec<Vec<String>> {
    common::ipc(&["shade", "qsTiles"])
        .1
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect::<Vec<_>>())
        .filter(|row| row.len() == 5)
        .collect()
}

/// The colour around a point (the middle of a 3 × 3 patch: anti-aliasing aside).
fn colour_at(shot: &Shot, (x, y): (f64, f64)) -> [u8; 3] {
    shot.rgb(x.round() as u32, y.round() as u32)
}

/// A two-part tile's icon target, from the box of its changed pixels: the icon's target is the box's height square at
/// its start (the target's colour changes, and the text beside it is no taller), QsTile.qml's `iconTarget`.
fn icon_target(found: Box2) -> ((f64, f64), (f64, f64)) {
    let side = f64::from(found.height);
    let centre = (
        f64::from(found.x) + side / 2.0,
        f64::from(found.y) + side / 2.0,
    );
    // A point of the target's fill clear of the glyph (24 of 44 dp: the glyph's half is under 0.3 of the side).
    let fill = (centre.0, centre.1 - side * 0.38);
    (centre, fill)
}

/// The two-part tile's body: right of its icon target (opens the details).
fn body(found: Box2) -> (f64, f64) {
    let side = f64::from(found.height);
    (
        f64::from(found.x) + side * 1.8,
        f64::from(found.y) + side / 2.0,
    )
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn network_tiles_states_toggles_and_details() {
    let rig = Rig::start();
    let primary = baseline_dark("primary");
    let bright = baseline_dark("surfaceBright");
    let highest = baseline_dark("surfaceContainerHighest");
    let lit = baseline_dark("primaryContainer");
    let programs = rig.programs.clone();
    let programs = programs.as_path();

    // Every network tile is offered with its backend's state (each tile's QML bindings over the fixtures; the hotspot's
    // in `hotspot`, last).
    let all = [
        ("internet", ["signal_wifi_4_bar", "Internet", "Home", "on"]),
        ("wifi", ["wifi", "Wi-Fi", "Home", "on"]),
        (
            "bt",
            ["bluetooth_connected", "Bluetooth", "Rig Headphones", "on"],
        ),
        (
            "airplane",
            ["airplanemode_inactive", "Airplane mode", "Off", "off"],
        ),
        ("vpn", ["vpn_key_off", "VPN", "Disconnected", "off"]),
        (
            "tailscale",
            ["device_hub", "Tailscale", "Disconnected", "off"],
        ),
    ];
    for (key, expected) in all {
        rig.expect_tile(key, expected);
    }
    let flags = |key: &str| {
        tiles()
            .into_iter()
            .find(|tile| tile[0] == key)
            .map(|tile| tile[4].clone())
            .unwrap_or_default()
    };
    assert!(flags("internet").contains("details:wifi"));
    assert!(flags("bt").contains("details:bluetooth"));
    assert!(!flags("airplane").contains("details"));
    for key in ["vpn", "tailscale"] {
        assert!(
            flags(key).contains(&format!("details:{key}")),
            "{key}: {}",
            flags(key)
        );
    }

    airplane(&rig, programs, primary, highest);
    bluetooth(&rig, primary, bright);
    wifi_and_internet(&rig, primary, bright);
    vpn(&rig, programs, primary, bright, lit);
    tailscale(&rig, programs, primary, bright, lit);
    hotspot(&rig, programs, primary, bright, lit);

    let log = rig.log();
    assert!(!log.contains("panicked"), "{log}");
}

/// Airplane mode: a single-target tile, filled with `primary` while on; a click turns it off (`rfkill unblock all`).
fn airplane(rig: &Rig, programs: &Path, primary: [u8; 3], highest: [u8; 3]) {
    rig.show_only("airplane");
    let (found, before, after) = rig.tile_box(
        || std::fs::write(programs.join("rfkill.json"), rfkill_listing(true)).unwrap(),
        || tiles().first().is_some_and(|tile| tile[3] == "On"),
    );
    rig.expect_tile(
        "airplane",
        ["airplanemode_active", "Airplane mode", "On", "on"],
    );
    // A point of the fill clear of the icon and the text: near the top edge, past the middle.
    let fill = (
        f64::from(found.x) + f64::from(found.width) * 0.62,
        f64::from(found.y) + f64::from(found.height) * 0.12,
    );
    assert!(
        near(colour_at(&before, fill), highest, 3),
        "off: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&after, fill), primary, 3),
        "on: {:?}",
        colour_at(&after, fill)
    );
    rig.click_at(found.centre());
    assert!(
        wait_for(Duration::from_secs(10), || program_log(programs, "rfkill")
            .contains(&"unblock all".to_owned())),
        "{:?}\n{}",
        program_log(programs, "rfkill"),
        rig.log()
    );
    rig.expect_tile(
        "airplane",
        ["airplanemode_inactive", "Airplane mode", "Off", "off"],
    );
    std::thread::sleep(Duration::from_millis(600));
    let off = colour_at(&rig.shot(), fill);
    assert!(near(off, highest, 3), "off again: {off:?}");
}

/// Bluetooth: the adapter switched off by the fake, then on again with a click on the icon (`Powered` set); a click on
/// the body opens the device list (TileDetails, kind "bluetooth").
fn bluetooth(rig: &Rig, primary: [u8; 3], bright: [u8; 3]) {
    rig.show_only("bt");
    let (found, before, after) = rig.tile_box(
        || {
            rig.bluez.set_property(
                fake_service::HCI0,
                fake_service::ADAPTER,
                "Powered",
                ov(false),
            )
        },
        || tiles().first().is_some_and(|tile| tile[3] == "Off"),
    );
    rig.expect_tile("bt", ["bluetooth_disabled", "Bluetooth", "Off", "off"]);
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&before, fill), primary, 3),
        "on: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&after, fill), bright, 3),
        "off: {:?}",
        colour_at(&after, fill)
    );
    rig.click_at(icon);
    let set = "Set /org/bluez/hci0 org.bluez.Adapter1 Powered Bool(true)";
    assert!(
        wait_for(Duration::from_secs(10), || rig.bluez.has_call(set)),
        "{:?}\n{}",
        rig.bluez.calls(),
        rig.log()
    );
    rig.expect_tile(
        "bt",
        ["bluetooth_connected", "Bluetooth", "Rig Headphones", "on"],
    );
    rig.click_at(body(found));
    assert!(
        wait_for(Duration::from_secs(10), || common::ipc(&[
            "shade", "status"
        ])
        .1
        .trim_end()
        .ends_with(" bluetooth")),
        "{}",
        common::ipc(&["shade", "status"]).1
    );
    close_details();
}

/// Wi-Fi and Internet: a click on Wi-Fi's icon switches the radio off (`WirelessEnabled` set), Internet's back on.
fn wifi_and_internet(rig: &Rig, primary: [u8; 3], bright: [u8; 3]) {
    rig.show_only("wifi");
    rig.expect_tile("wifi", ["wifi", "Wi-Fi", "Home", "on"]);
    let wireless_off = "Set /org/freedesktop/NetworkManager org.freedesktop.NetworkManager WirelessEnabled Bool(false)";
    let wireless_on = "Set /org/freedesktop/NetworkManager org.freedesktop.NetworkManager WirelessEnabled Bool(true)";
    // The icon: switching the radio off by the fake changes the target's colour.
    let (found, before, off) = rig.tile_box(
        || {
            rig.nm.set_property(
                fake_service::NM_PATH,
                fake_service::NM,
                "WirelessEnabled",
                ov(false),
            )
        },
        || tiles().first().is_some_and(|tile| tile[3] == "Off"),
    );
    rig.expect_tile("wifi", ["wifi_off", "Wi-Fi", "Off", "off"]);
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&before, fill), primary, 3),
        "on: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&off, fill), bright, 3),
        "off: {:?}",
        colour_at(&off, fill)
    );
    rig.click_at(icon);
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.has_call(wireless_on)),
        "{:?}\n{}",
        rig.nm.calls(),
        rig.log()
    );
    rig.expect_tile("wifi", ["wifi", "Wi-Fi", "Home", "on"]);
    rig.click_at(icon);
    assert!(
        wait_for(Duration::from_secs(10), || rig.nm.has_call(wireless_off)),
        "{:?} {:?}\n{}",
        rig.nm.calls(),
        tiles(),
        rig.log()
    );
    rig.expect_tile("wifi", ["wifi_off", "Wi-Fi", "Off", "off"]);

    // Internet with the radio off: "Off", still available (a Wi-Fi device); a click on its icon turns Wi-Fi on.
    rig.show_only("internet");
    rig.expect_tile("internet", ["signal_wifi_off", "Internet", "Off", "off"]);
    let calls = rig
        .nm
        .calls()
        .iter()
        .filter(|call| call.as_str() == wireless_on)
        .count();
    let (found, _, on) = rig.tile_box(
        || {
            rig.nm.set_property(
                fake_service::NM_PATH,
                fake_service::NM,
                "WirelessEnabled",
                ov(true),
            )
        },
        || tiles().first().is_some_and(|tile| tile[3] == "Home"),
    );
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&on, fill), primary, 3),
        "on: {:?}",
        colour_at(&on, fill)
    );
    rig.nm.set_property(
        fake_service::NM_PATH,
        fake_service::NM,
        "WirelessEnabled",
        ov(false),
    );
    rig.expect_tile("internet", ["signal_wifi_off", "Internet", "Off", "off"]);
    rig.click_at(icon);
    assert!(
        wait_for(Duration::from_secs(10), || {
            rig.nm
                .calls()
                .iter()
                .filter(|call| call.as_str() == wireless_on)
                .count()
                > calls
        }),
        "{:?}",
        rig.nm.calls()
    );
    rig.expect_tile("internet", ["signal_wifi_4_bar", "Internet", "Home", "on"]);
}

/// Hotspot: started by a click on its icon (`nmcli connection up uuid <hotspot>`); its details show the state row lit
/// and the filled save button.
fn hotspot(rig: &Rig, programs: &Path, primary: [u8; 3], bright: [u8; 3], lit: [u8; 3]) {
    rig.expect_tile("hotspot", ["wifi_tethering_off", "Hotspot", "Off", "off"]);
    assert!(
        tiles()
            .iter()
            .any(|tile| tile[0] == "hotspot" && tile[4].contains("details:hotspot"))
    );
    rig.show_only("hotspot");
    let up = format!("connection up uuid {HOTSPOT}");
    let down = format!("connection down uuid {HOTSPOT}");
    // The fixture's listing with the hotspot activated (read at NmConnections' next poll): its place from the change.
    let (found, before, after) = rig.tile_box(
        || {
            std::fs::copy(
                programs.join(format!("up-{HOTSPOT}.txt")),
                programs.join("connections.txt"),
            )
            .unwrap();
        },
        || tiles().first().is_some_and(|tile| tile[3] == "On"),
    );
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&before, fill), bright, 3),
        "off: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&after, fill), primary, 3),
        "on: {:?}",
        colour_at(&after, fill)
    );
    // A click on the icon while on: down.
    rig.click_at(icon);
    assert!(
        wait_for(Duration::from_secs(10), || program_log(programs, "nmcli")
            .contains(&down)),
        "{:?}\n{}",
        program_log(programs, "nmcli"),
        rig.log()
    );
    rig.expect_tile("hotspot", ["wifi_tethering_off", "Hotspot", "Off", "off"]);
    rig.click_at(icon);
    assert!(wait_for(Duration::from_secs(10), || program_log(
        programs, "nmcli"
    )
    .contains(&up)));
    rig.expect_tile("hotspot", ["wifi_tethering", "Hotspot", "On", "on"]);

    // The details: the state row lit (on), the name and the passphrase fields, the filled save button.
    open_details("hotspot");
    std::thread::sleep(Duration::from_millis(800));
    let shot = rig.shot();
    shot.save(&rig.dir.join("details-hotspot.png"));
    let shade = rig.shade_box();
    let row = rig.px(48.0 * 0.6);
    assert_eq!(
        bands(&shot, shade, lit, rig.px(120.0), row),
        1,
        "the hotspot's state row lit"
    );
    let button = f64::from(rig.px(30.0));
    assert!(
        count_colour(&shot, shade, primary) as f64 > button * button * 0.6,
        "the save button"
    );
    // The passphrase was read for the fields (`nmcli -s ...`), never logged by the shell.
    assert!(
        program_log(programs, "nmcli")
            .iter()
            .any(|line| line.starts_with("-s -t -f 802-11-wireless.ssid"))
    );
    assert!(!rig.log().contains("made-up-pass"), "{}", rig.log());
    close_details();
}

/// VPN: brought up by a click on its icon (the profile used last, wg-home); the details light its row.
fn vpn(rig: &Rig, programs: &Path, primary: [u8; 3], bright: [u8; 3], lit: [u8; 3]) {
    rig.show_only("vpn");
    rig.expect_tile("vpn", ["vpn_key_off", "VPN", "Disconnected", "off"]);
    let (found, before, after) = rig.tile_box(
        || {
            std::fs::copy(
                programs.join(format!("up-{WG_HOME}.txt")),
                programs.join("connections.txt"),
            )
            .unwrap();
        },
        || tiles().first().is_some_and(|tile| tile[3] == "wg-home"),
    );
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&before, fill), bright, 3),
        "off: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&after, fill), primary, 3),
        "on: {:?}",
        colour_at(&after, fill)
    );
    open_details("vpn");
    std::thread::sleep(Duration::from_millis(800));
    let shot = rig.shot();
    shot.save(&rig.dir.join("details-vpn.png"));
    let row = rig.px(48.0 * 0.6);
    assert_eq!(
        bands(&shot, rig.shade_box(), lit, rig.px(120.0), row),
        1,
        "wg-home's row lit"
    );
    close_details();
    // A click on the icon while up takes every profile down.
    rig.click_at(icon);
    let down = format!("connection down uuid {WG_HOME}");
    assert!(
        wait_for(Duration::from_secs(10), || program_log(programs, "nmcli")
            .contains(&down)),
        "{:?}\n{}",
        program_log(programs, "nmcli"),
        rig.log()
    );
    rig.expect_tile("vpn", ["vpn_key_off", "VPN", "Disconnected", "off"]);
    rig.click_at(icon);
    let up = format!("connection up uuid {WG_HOME}");
    assert!(wait_for(Duration::from_secs(10), || program_log(
        programs, "nmcli"
    )
    .contains(&up)));
    rig.expect_tile("vpn", ["vpn_key", "VPN", "wg-home", "on"]);
}

/// Tailscale: up by a click on its icon (`tailscale up --timeout=300s`); the details light the connection's row and
/// this device's.
fn tailscale(rig: &Rig, programs: &Path, primary: [u8; 3], bright: [u8; 3], lit: [u8; 3]) {
    rig.show_only("tailscale");
    rig.expect_tile(
        "tailscale",
        ["device_hub", "Tailscale", "Disconnected", "off"],
    );
    let (found, before, after) = rig.tile_box(
        || {
            std::fs::copy(programs.join("running.json"), programs.join("status.json")).unwrap();
        },
        || tiles().first().is_some_and(|tile| tile[3] == "2 online"),
    );
    let (icon, fill) = icon_target(found);
    assert!(
        near(colour_at(&before, fill), bright, 3),
        "off: {:?}",
        colour_at(&before, fill)
    );
    assert!(
        near(colour_at(&after, fill), primary, 3),
        "on: {:?}",
        colour_at(&after, fill)
    );
    open_details("tailscale");
    std::thread::sleep(Duration::from_millis(800));
    let shot = rig.shot();
    shot.save(&rig.dir.join("details-tailscale.png"));
    let row = rig.px(48.0 * 0.6);
    assert_eq!(
        bands(&shot, rig.shade_box(), lit, rig.px(120.0), row),
        2,
        "the connection and this device lit"
    );
    close_details();
    rig.click_at(icon);
    assert!(
        wait_for(Duration::from_secs(10), || program_log(
            programs,
            "tailscale"
        )
        .contains(&"down".to_owned())),
        "{:?}\n{}",
        program_log(programs, "tailscale"),
        rig.log()
    );
    rig.expect_tile(
        "tailscale",
        ["device_hub", "Tailscale", "Disconnected", "off"],
    );
    rig.click_at(icon);
    assert!(wait_for(Duration::from_secs(10), || {
        program_log(programs, "tailscale").contains(&"up --timeout=300s".to_owned())
    }));
    rig.expect_tile("tailscale", ["device_hub", "Tailscale", "2 online", "on"]);
}

/// `ipc shade details <tile>`, then waits for `status` to name it.
fn open_details(tile: &str) {
    let (code, _) = common::ipc(&["shade", "details", tile]);
    assert_eq!(code, 0);
    assert!(
        wait_for(Duration::from_secs(10), || common::ipc(&[
            "shade", "status"
        ])
        .1
        .trim_end()
        .ends_with(&format!(" {tile}"))),
        "the {tile} details did not open: {}",
        common::ipc(&["shade", "status"]).1
    );
}

/// Back to the tiles: Shade.qml's `details("")` closes the details.
fn close_details() {
    let _ = common::ipc(&["shade", "details", ""]);
    let _ = wait_for(Duration::from_secs(5), || {
        common::ipc(&["shade", "status"])
            .1
            .trim_end()
            .ends_with(" -")
    });
}
