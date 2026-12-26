// hyper-shell, no QML counterpart: what tests/rig_tiles_tools.rs needs besides tests/common: the private PipeWire,
// the stand-in programs for HYPER_SHELL_LPSTAT, HYPER_SHELL_CUPS_BIN, HYPER_SHELL_DF, HYPER_SHELL_RECORDER and
// HYPER_SHELL_DMS (a few lines of POSIX sh written by the test, as the QML shell's README describes its mocks), the
// pointer, and the pixel checks.
//
// Owner: p2-tiles-tools.

#![allow(dead_code)]

pub mod pipewire;

use std::path::{Path, PathBuf};
use std::process::Command;

/// The fixtures of the tools' tiles.
pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/p2-tiles-tools")
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// A stand-in program `name` in `dir`: it appends its arguments to `<dir>/<name>.log` and runs `body` with `$DIR` set.
pub fn fixture_program(dir: &Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    let script = format!(
        "#!/bin/sh\nDIR={dir}\nprintf '%s\\n' \"$*\" >> {log}\n{body}\n",
        dir = quoted(dir),
        log = quoted(&dir.join(format!("{name}.log"))),
    );
    std::fs::write(&path, script).expect("the fixture program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("its mode");
    path.display().to_string()
}

/// The argument lines a stand-in logged.
pub fn program_log(dir: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(format!("{name}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The stand-in lpstat: the P0 tests' listings (`-r`, `-p`, `-o`).
pub fn fixture_lpstat(dir: &Path) -> String {
    let lpstat = fixtures().join("lpstat");
    fixture_program(
        dir,
        "lpstat",
        &format!(
            "case \"$1\" in\n  -r) cat {} ;;\n  -p) cat {} ;;\n  -o) cat {} ;;\nesac",
            quoted(&lpstat.join("status.txt")),
            quoted(&lpstat.join("printers.txt")),
            quoted(&lpstat.join("jobs.txt")),
        ),
    )
}

/// The stand-in CUPS programs (`cupsdisable`, `cupsenable`, `cancel`) in `dir`, which becomes HYPER_SHELL_CUPS_BIN.
pub fn fixture_cups_bin(dir: &Path) {
    for name in ["cupsdisable", "cupsenable", "cancel"] {
        fixture_program(dir, name, "exit 0");
    }
}

/// The stand-in df: two disks, `/` half full and `/data` 95 % full (the error colour's gauge).
pub fn fixture_df(dir: &Path) -> String {
    fixture_program(
        dir,
        "df",
        "printf 'Filesystem 1024-blocks Used Avail Capacity Mounted on\\n'\n\
         printf '/dev/vda2 1000000 500000 500000 50%% /\\n'\n\
         printf '/dev/vdb1 2000000 1900000 100000 95%% /data\\n'",
    )
}

/// SIGINT back to its default action in the test process, once, so that the shell under test and the stand-in
/// recorder it starts inherit the default (src/core/screen_recorder.rs's unit tests do the same). A test run started as
/// a background job of a non-interactive shell (`cargo test &`, or the rig's command started that way) inherits SIGINT
/// ignored, its children inherit that through `exec`, and a POSIX shell cannot trap a signal that was ignored on
/// entry: the stand-in's `trap` would not take the tile's SIGINT and the recording would never end.
pub fn deliver_sigint() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: `signal` with `SIG_DFL` installs no handler; it only resets the disposition, which every thread of
        // the test process shares and which `spawn` passes on to the shell under test.
        let previous = unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
        assert_ne!(previous, libc::SIG_ERR, "SIGINT's default action");
    });
}

/// The stand-in recorder: it writes the file after `-f` and ends with 0 on SIGINT, as wf-recorder finishes its file.
/// SIGINT gets its default action in the test process first ([`deliver_sigint`]), before the shell starts.
pub fn fixture_recorder(dir: &Path) -> String {
    deliver_sigint();
    fixture_program(
        dir,
        "recorder",
        "file=''\nwhile [ $# -gt 0 ]; do [ \"$1\" = -f ] && file=\"$2\"; shift; done\n\
         printf 'frames' > \"$file\"\ntrap 'exit 0' INT\nwhile :; do sleep 0.05; done",
    )
}

/// The stand-in hyper-screenshot (HYPER_SHELL_DMS): `color pick` prints a colour; `screenshot MODE` only logs.
pub fn fixture_dms(dir: &Path) -> String {
    fixture_program(
        dir,
        "dms",
        "case \"$1\" in\n  color) printf '#3366CC\\n' ;;\nesac\nexit 0",
    )
}

/// `hypertk-pointer`: `$HYPERTK_POINTER`, else the test's own or HyperTK's target directory (`common::hypertk_program`).
pub fn pointer_program() -> PathBuf {
    super::common::hypertk_program("hypertk-pointer", "HYPERTK_POINTER")
}

/// A left click at a point of an output (logical px; `extent` is the output's logical size).
pub fn click(output: &str, extent: (f64, f64), (x, y): (f64, f64)) {
    let status = Command::new(pointer_program())
        .args(["--output", output, "--extent"])
        .args([extent.0.round().to_string(), extent.1.round().to_string()])
        // The virtual pointer needs a moment to join the seat; it stays a while after the click.
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        .args(["wait", "300", "click", "wait", "600"])
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// Moves the pointer to a point of an output (logical px; `extent` is the output's logical size) without a click: what
/// the point's hover handlers see.
pub fn hover(output: &str, extent: (f64, f64), (x, y): (f64, f64)) {
    let status = Command::new(pointer_program())
        .args(["--output", output, "--extent"])
        .args([extent.0.round().to_string(), extent.1.round().to_string()])
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        .args(["wait", "300"])
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// `over` drawn over `under` at `opacity` (straight alpha, rounded): a state layer's colour on its row.
pub fn blend(under: [u8; 3], over: [u8; 3], opacity: f64) -> [u8; 3] {
    let channel = |under: u8, over: u8| {
        (f64::from(under) + (f64::from(over) - f64::from(under)) * opacity).round() as u8
    };
    [
        channel(under[0], over[0]),
        channel(under[1], over[1]),
        channel(under[2], over[2]),
    ]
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

/// The horizontal bands inside `within` whose rows each hold a run of at least `min_width` pixels of `colour` (within
/// 3), at least `min_height` rows high: each band's box (the rows, and the widest run's columns). The rows of a details
/// list in one colour.
pub fn bands(
    shot: &Shot,
    within: Box2,
    colour: [u8; 3],
    min_width: u32,
    min_height: u32,
) -> Vec<Box2> {
    let longest_run = |y: u32| {
        let (mut best, mut run, mut start) = ((0, 0), 0, 0);
        for x in within.x..(within.x + within.width).min(shot.width) {
            if near(shot.rgb(x, y), colour, 3) {
                if run == 0 {
                    start = x;
                }
                run += 1;
                if run > best.1 {
                    best = (start, run);
                }
            } else {
                run = 0;
            }
        }
        best
    };
    let mut found = Vec::new();
    let mut current: Option<Box2> = None;
    for y in within.y..(within.y + within.height).min(shot.height) {
        let (start, run) = longest_run(y);
        if run >= min_width {
            current = Some(match current {
                None => Box2 {
                    x: start,
                    y,
                    width: run,
                    height: 1,
                },
                Some(band) => Box2 {
                    height: band.height + 1,
                    width: band.width.max(run),
                    x: if run > band.width { start } else { band.x },
                    ..band
                },
            });
        } else if let Some(band) = current.take()
            && band.height >= min_height
        {
            found.push(band);
        }
    }
    if let Some(band) = current
        && band.height >= min_height
    {
        found.push(band);
    }
    found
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

/// The bounding box of the pixels of `colour` (within 3) inside `within`.
pub fn colour_box(shot: &Shot, within: Box2, colour: [u8; 3]) -> Option<Box2> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for y in within.y..(within.y + within.height).min(shot.height) {
        for x in within.x..(within.x + within.width).min(shot.width) {
            if near(shot.rgb(x, y), colour, 3) {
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
