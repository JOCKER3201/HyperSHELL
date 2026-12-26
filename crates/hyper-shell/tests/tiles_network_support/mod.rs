// hyper-shell, no QML counterpart: what tests/rig_tiles_network.rs needs besides tests/common: the fake
// NetworkManager and the fake BlueZ on the rig's bus (which the shell uses as its system bus), the stand-in programs
// for HYPER_SHELL_NMCLI, HYPER_SHELL_RFKILL and HYPER_SHELL_TAILSCALE, the pointer, and the pixel checks.
//
// Owner: p2-tiles-network.

#![allow(dead_code)]

pub mod fake_service;

use std::path::{Path, PathBuf};
use std::process::Command;

/// The fixtures of the network tiles.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-tiles-network")
}

/// The uuids of the nmcli fixture's profiles.
pub const WG_HOME: &str = "0f8c1b2a-1111-4222-8333-000000000003";
pub const HOTSPOT: &str = "0f8c1b2a-1111-4222-8333-000000000005";

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A stand-in program `name` in `dir` (a few lines of POSIX sh written by the test, as the QML shell's README describes
/// its mocks): it appends its arguments to `<dir>/<name>.log` and runs `body` with `$DIR` set.
pub fn fixture_program(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let script = format!(
        "#!/bin/sh\nDIR={dir}\nprintf '%s\\n' \"$*\" >> {log}\n{body}\n",
        dir = quoted(dir),
        log = quoted(&dir.join(format!("{name}.log"))),
    );
    std::fs::write(&path, script).expect("the fixture program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    path
}

/// The argument lines a stand-in logged.
pub fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The stand-in nmcli (the unit tests' fixture: nmcliOutput's commands answered from the fixture's files; `connection
/// up|down uuid U` replaces the listing with `up-U.txt`/`down-U.txt`; the editor's script on stdin is discarded).
pub fn fixture_nmcli(dir: &Path) -> PathBuf {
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
}

/// rfkill's JSON listing (Bluetooth and Wi-Fi, blocked or not).
pub fn rfkill_listing(blocked: bool) -> String {
    let word = if blocked { "blocked" } else { "unblocked" };
    format!(
        r#"{{"rfkilldevices": [{{"id": 0, "type": "bluetooth", "device": "hci0", "soft": "{word}", "hard": "unblocked"}}, {{"id": 1, "type": "wlan", "device": "phy0", "soft": "{word}", "hard": "unblocked"}}]}}"#
    )
}

/// The stand-in rfkill: `-J` prints `rfkill.json`; `block all` and `unblock all` change it.
pub fn fixture_rfkill(dir: &Path) -> PathBuf {
    std::fs::write(dir.join("rfkill.json"), rfkill_listing(false)).unwrap();
    std::fs::write(dir.join("rfkill-blocked.json"), rfkill_listing(true)).unwrap();
    std::fs::write(dir.join("rfkill-unblocked.json"), rfkill_listing(false)).unwrap();
    fixture_program(
        dir,
        "rfkill",
        r#"case "$1" in
  -J) cat "$DIR/rfkill.json" ;;
  block) cp "$DIR/rfkill-blocked.json" "$DIR/rfkill.json" ;;
  unblock) cp "$DIR/rfkill-unblocked.json" "$DIR/rfkill.json" ;;
esac
exit 0"#,
    )
}

/// The stand-in tailscale: `status --json` prints `status.json` (stopped at first); `up` and `login` make it running,
/// `down` stopped. It never prints a login page (nothing is opened).
pub fn fixture_tailscale(dir: &Path) -> PathBuf {
    for name in ["running.json", "stopped.json", "needs-login.json"] {
        std::fs::copy(fixtures().join("tailscale").join(name), dir.join(name)).unwrap();
    }
    std::fs::copy(
        fixtures().join("tailscale/stopped.json"),
        dir.join("status.json"),
    )
    .unwrap();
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
}

/// `hypertk-pointer`: `$HYPERTK_POINTER`, else the test's own or HyperTK's target directory (`common::hypertk_program`).
pub fn pointer_program() -> PathBuf {
    super::common::hypertk_program("hypertk-pointer", "HYPERTK_POINTER")
}

/// A left click at a point of an output (logical px; `extent` is the output's logical size).
pub fn click(output: &str, extent: (f64, f64), (x, y): (f64, f64)) {
    // The new virtual pointer comes first a few pixels off: a pointer already resting on the point (the last click's)
    // would make no motion, and the surface would get no enter for the press.
    let (x, y) = (x.round(), y.round());
    let near = ((x - 4.0).max(0.0), (y - 4.0).max(0.0));
    let status = Command::new(pointer_program())
        .args(["--output", output, "--extent"])
        .args([extent.0.round().to_string(), extent.1.round().to_string()])
        // The virtual pointer needs a moment to join the seat; it stays a while after the click.
        .args([
            "wait",
            "300",
            "move",
            &near.0.to_string(),
            &near.1.to_string(),
        ])
        .args(["wait", "100", "move", &x.to_string(), &y.to_string()])
        .args(["wait", "300", "click", "wait", "300"])
        // Then off the tiles (the shade's empty bottom), so that no hover tints the next screenshot.
        .args([
            "move".to_owned(),
            (extent.0 / 2.0).round().to_string(),
            (extent.1 - 12.0).round().to_string(),
            "wait".to_owned(),
            "400".to_owned(),
        ])
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A screenshot (straight RGBA8, physical pixels).
#[derive(Clone)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Shot {
    /// Writes the shot as a PNG (kept under the test's directory, for a look after a failure).
    pub fn save(&self, path: &Path) {
        let file = std::fs::File::create(path).expect("the PNG file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&self.rgba))
            .expect("the PNG written");
    }

    pub fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2]]
    }
}

/// A rectangle in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Box2 {
    pub fn centre(&self) -> (f64, f64) {
        (
            f64::from(self.x) + f64::from(self.width) / 2.0,
            f64::from(self.y) + f64::from(self.height) / 2.0,
        )
    }
}

/// Whether two colours are within `tolerance` in every channel.
pub fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

/// The bounding box of the pixels that differ (by more than 24 in a channel) between two shots, inside `within`.
pub fn changed_box(before: &Shot, after: &Shot, within: Box2) -> Option<Box2> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for y in within.y..(within.y + within.height).min(before.height) {
        for x in within.x..(within.x + within.width).min(before.width) {
            if !near(before.rgb(x, y), after.rgb(x, y), 24) {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    (left <= right).then(|| Box2 {
        x: left,
        y: top,
        width: right - left + 1,
        height: bottom - top + 1,
    })
}

/// The number of horizontal bands (runs of consecutive rows, each at least `min_height` rows high) inside `within`
/// whose rows hold a run of at least `min_width` pixels of `colour` (within 3): the lit rows of a details list.
pub fn bands(shot: &Shot, within: Box2, colour: [u8; 3], min_width: u32, min_height: u32) -> usize {
    let longest_run = |y: u32| {
        let (mut longest, mut run) = (0, 0);
        for x in within.x..(within.x + within.width).min(shot.width) {
            if near(shot.rgb(x, y), colour, 3) {
                run += 1;
                longest = longest.max(run);
            } else {
                run = 0;
            }
        }
        longest
    };
    let mut count = 0;
    let mut run = 0;
    for y in within.y..(within.y + within.height).min(shot.height) {
        if longest_run(y) >= min_width {
            run += 1;
        } else {
            if run >= min_height {
                count += 1;
            }
            run = 0;
        }
    }
    if run >= min_height {
        count += 1;
    }
    count
}

/// How many pixels inside `within` are `colour` (within 3).
pub fn count_colour(shot: &Shot, within: Box2, colour: [u8; 3]) -> usize {
    let mut count = 0;
    for y in within.y..(within.y + within.height).min(shot.height) {
        for x in within.x..(within.x + within.width).min(shot.width) {
            if near(shot.rgb(x, y), colour, 3) {
                count += 1;
            }
        }
    }
    count
}
