// hyper-shell, no QML counterpart: rig tests of the tools' tiles (Audio output, Audio input, Mic access, Screen record,
// Screenshot, Color picker, Printers, Disk usage) and their details (docs/SHELL.md, "P2: tests").
//
// The shell runs in the rig with a private PipeWire (tests/tiles_tools_support/pipewire.rs; the shell gets its
// PIPEWIRE_REMOTE) and stand-ins named by HYPER_SHELL_LPSTAT, HYPER_SHELL_CUPS_BIN, HYPER_SHELL_DF,
// HYPER_SHELL_RECORDER and HYPER_SHELL_DMS (written by the test into its directory). Each tile's state is read from
// `ipc shade qsTiles`; the details are opened with `ipc shade details <tile>` and checked by pixels: their rows in the
// details rows' colours with the default theme (baseline.js, dark: a chosen row `primaryContainer`, the others
// `surfaceContainerHighest`, a filled button `primary`, a nearly full disk's gauge `error`), and what a click with
// `hypertk-pointer` on a row or a button does is read back from the daemon (`pw-dump`) or the stand-in's log.
//
// Expected values come from the QML files (labels, icons, texts), the fixtures, Quickshell's cubic volume rule as
// hypertk-pipewire's contract states it (a linear 0.125 is a volume of 0.5) and `pw-dump`, never from the code under
// test. The rig's Hyprland gets HyperDE's layer rules for the shell first (tests/common applies them), so that the
// frame does not cover the shade. The test runs once more in a child process that starts with SIGINT ignored, so that
// the recorder's SIGINT stop does not depend on how the test run was started.
//
// Owner: p2-tiles-tools.

mod common;
mod tiles_tools_support;

use std::path::Path;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;

use tiles_tools_support::pipewire::PrivatePipewire;
use tiles_tools_support::{
    Box2, Shot, bands, blend, click, colour_box, count_colour, fixture_cups_bin, fixture_df,
    fixture_dms, fixture_lpstat, fixture_recorder, hover, program_log,
};

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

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

/// `ipc shade qsTiles`: `key, icon, label, secondary, flags` per tile.
fn tiles() -> Vec<Vec<String>> {
    common::ipc(&["shade", "qsTiles"])
        .1
        .lines()
        .map(|line| line.split('\t').map(str::to_owned).collect::<Vec<_>>())
        .filter(|row| row.len() == 5)
        .collect()
}

/// The shell with its PipeWire and stand-ins, and where its shade is.
struct Rig {
    shell: common::RunningShell,
    programs: std::path::PathBuf,
    pipewire: PrivatePipewire,
    screen: String,
    scale: f64,
    extent: (f64, f64),
}

impl Rig {
    fn start() -> Option<Rig> {
        let dir = common::test_dir("tiles-tools");
        let programs = dir.join("programs");
        std::fs::create_dir_all(&programs).unwrap();
        let Some(pipewire) = PrivatePipewire::start(&dir) else {
            println!("skipped: no pipewire in PATH");
            return None;
        };
        pipewire.set_default("default.audio.sink", "test-sink");
        pipewire.set_default("default.audio.source", "test-source");
        let lpstat = fixture_lpstat(&programs);
        fixture_cups_bin(&programs);
        let df = fixture_df(&programs);
        let recorder = fixture_recorder(&programs);
        let dms = fixture_dms(&programs);
        let remote = pipewire.remote();
        let cups_bin = programs.display().to_string();
        let shell = common::start_shell_in(
            &dir,
            &[
                ("HYPER_SHELL_INPUT", INPUT),
                // The modules the shade needs (the panel's pull, the notifications its other panel shows).
                ("HYPER_SHELL_MODULES", "Wallpaper,Notifications,Shade"),
                ("PIPEWIRE_REMOTE", &remote),
                ("HYPER_SHELL_LPSTAT", &lpstat),
                ("HYPER_SHELL_CUPS_BIN", &cups_bin),
                ("HYPER_SHELL_DF", &df),
                ("HYPER_SHELL_RECORDER", &recorder),
                ("HYPER_SHELL_DMS", &dms),
            ],
            Duration::from_secs(30),
        );
        let mut rig = Rig {
            shell,
            programs,
            pipewire,
            screen: String::new(),
            scale: 1.0,
            extent: (0.0, 0.0),
        };
        rig.open_quick_settings();
        Some(rig)
    }

    fn log(&self) -> String {
        self.shell.log_text()
    }

    /// `ipc shade openOn <the rig's first output> quickSettings`, then where it opened. Always the first output (the
    /// 1280 x 720 one at scale 1), never the focused one: an earlier test binary in the same rig may leave the focus
    /// on the other output, where the details' buttons are narrower in logical px than the bands looked for below.
    fn open_quick_settings(&mut self) {
        let first = common::monitors()
            .into_iter()
            .next()
            .and_then(|monitor| monitor["name"].as_str().map(str::to_owned))
            .expect("a monitor in the rig");
        let (code, _) = common::ipc(&["shade", "openOn", &first, "quickSettings"]);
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
        self.extent = (
            monitor["width"].as_f64().unwrap_or(0.0) / self.scale,
            monitor["height"].as_f64().unwrap_or(0.0) / self.scale,
        );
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

    /// The flags of a tile's row.
    fn flags(&self, key: &str) -> String {
        tiles()
            .into_iter()
            .find(|tile| tile[0] == key)
            .map(|tile| tile[4].clone())
            .unwrap_or_default()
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

    /// A click at a point of the screenshot (physical pixels).
    fn click_at(&self, (x, y): (f64, f64)) {
        click(&self.screen, self.extent, (x / self.scale, y / self.scale));
    }

    /// Moves the pointer to a point of the screenshot (physical pixels) without a click.
    fn hover_at(&self, (x, y): (f64, f64)) {
        hover(&self.screen, self.extent, (x / self.scale, y / self.scale));
    }

    /// Moves the pointer off the details' rows, to the shade's bottom edge (centred, 8 logical px up). A click leaves
    /// the pointer where it clicked, and a row under it is drawn with its hover state layer (OptionRow's
    /// `rowHover.hovered ? 0.08`), no longer in the row's colour; whether the row under a resting pointer is hovered
    /// when the next details open depends on whether the compositor sends it an enter, so each details screenshot
    /// is taken with the pointer here.
    fn park_pointer(&self) {
        let shade = self.shade_box();
        self.hover_at((
            f64::from(shade.x) + f64::from(shade.width) / 2.0,
            f64::from(shade.y + shade.height) - f64::from(self.px(8.0)),
        ));
    }

    /// Logical px in the screenshot's pixels (a details row is at least 48 logical px × the profile's px per dp, which
    /// is at least 0.5 on the rig's outputs: the counts below are minimums).
    fn px(&self, logical: f64) -> u32 {
        (logical * self.scale) as u32
    }

    /// `ipc shade details <tile>`, then waits for `status` to name it and the details to settle.
    fn open_details(&mut self, tile: &str) {
        if !common::ipc(&["shade", "status"])
            .1
            .starts_with(&self.screen)
        {
            self.open_quick_settings();
        }
        let (code, _) = common::ipc(&["shade", "details", tile]);
        assert_eq!(code, 0);
        assert!(
            wait_for(Duration::from_secs(10), || common::ipc(&[
                "shade", "status"
            ])
            .1
            .trim_end()
            .ends_with(&format!(" {tile}"))),
            "the {tile} details did not open: {}\n{}",
            common::ipc(&["shade", "status"]).1,
            self.log()
        );
        self.park_pointer();
        self.settled_shot();
    }

    /// A screenshot once the shade has settled: two screenshots in a row, 150 ms apart, show the same pixels in the
    /// shade's layer (the details' open animation, the switch's and the buttons' colour transitions are over). A fixed
    /// pause after opening was not enough under load (a colour still between two states fails the pixel checks). After
    /// 10 s without two equal screenshots the last one is returned (the checks then say what they miss).
    fn settled_shot(&self) -> Shot {
        let deadline = Instant::now() + Duration::from_secs(10);
        let shade = self.shade_box();
        let region = |shot: &Shot| -> Vec<u8> {
            let mut bytes = Vec::new();
            for y in shade.y..(shade.y + shade.height).min(shot.height) {
                let start = ((y * shot.width + shade.x) * 4) as usize;
                let end = ((y * shot.width + (shade.x + shade.width).min(shot.width)) * 4) as usize;
                bytes.extend_from_slice(&shot.rgba[start..end]);
            }
            bytes
        };
        let mut previous = self.shot();
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let next = self.shot();
            if region(&next) == region(&previous) || Instant::now() >= deadline {
                return next;
            }
            previous = next;
        }
    }

    /// The details' rows of `colour`: bands at least a quarter of the shade wide and 20 logical px high. A quarter: in
    /// the split shade a row is half the shade wide, and a line of its text with a trailing icon leaves a run of the
    /// row's colour of less than a third of the shade between them (the disks' "512 MB / 1 GB (50%)" and the check),
    /// which would cut a row in two.
    fn rows(&self, shot: &Shot, colour: [u8; 3]) -> Vec<Box2> {
        let shade = self.shade_box();
        bands(shot, shade, colour, shade.width / 4, self.px(20.0))
    }

    /// Waits for the shade to be closed.
    fn expect_shade_closed(&self) {
        assert!(
            wait_for(Duration::from_secs(10), || common::ipc(&[
                "shade", "status"
            ])
            .1
            .trim()
                == "closed"),
            "the shade stayed open: {}",
            common::ipc(&["shade", "status"]).1
        );
    }
}

#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn tools_tiles_states_and_details() {
    let Some(mut rig) = Rig::start() else {
        return;
    };
    // Every tool tile with its backend's state (each tile's QML bindings over the fixtures; PipeWire's nodes at their
    // full volume, 1.0).
    let all = [
        (
            "audio_output",
            ["volume_up", "Audio output", "100% · Test Sink", "on"],
        ),
        (
            "audio_input",
            ["headset_mic", "Audio input", "100% · Test Source", "on"],
        ),
        ("mictoggle", ["mic", "Mic access", "Available", "on"]),
        (
            "printers",
            ["print", "Printers", "Printers: 3 - Jobs: 2", "on"],
        ),
        ("diskusage", ["storage", "Disk usage", "50% used", "off"]),
        ("screenshot", ["screenshot_region", "Screenshot", "", "off"]),
        ("colorpicker", ["colorize", "Color picker", "", "off"]),
        (
            "screenrecord",
            ["screen_record", "Screen record", "Start", "off"],
        ),
    ];
    for (key, expected) in all {
        rig.expect_tile(key, expected);
    }
    for key in [
        "audio_output",
        "audio_input",
        "printers",
        "diskusage",
        "screenshot",
        "colorpicker",
        "screenrecord",
    ] {
        assert!(
            rig.flags(key).contains(&format!("details:{key}")),
            "{key}: {}",
            rig.flags(key)
        );
    }
    assert!(!rig.flags("mictoggle").contains("details"));

    audio(&mut rig);
    printers(&mut rig);
    disk_usage(&mut rig);
    screenshot(&mut rig);
    color_picker(&mut rig);
    screen_record(&mut rig);

    let log = rig.log();
    assert!(!log.contains("panicked"), "{log}");
}

/// [`tools_tiles_states_and_details`] run again by the test binary in a child process that starts with SIGINT ignored
/// (as a background job of a non-interactive shell does): the shell under test and the stand-in recorder still get
/// SIGINT's default action, so Stop still ends the recording. The child gets the rig's environment (the variables the
/// tests read) and nothing else.
#[test]
#[ignore = "needs the rig: cargo xtask rig run -- cargo test --offline -p hyper-shell -- --ignored --test-threads=1"]
fn tools_tiles_pass_when_sigint_was_ignored_at_start() {
    use std::os::unix::process::CommandExt;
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
    let mut command = std::process::Command::new(std::env::current_exe().expect("the test binary"));
    command
        .args([
            "--exact",
            "--ignored",
            "--test-threads=1",
            "tools_tiles_states_and_details",
        ])
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| {
            let name = name.to_string_lossy();
            NAMES.contains(&name.as_ref())
                || name.starts_with("VK_")
                || name.starts_with("MESA_")
                || name.starts_with("__GLX_")
                || name.starts_with("__EGL_")
                || name.starts_with("HYPERTK_")
        }))
        .stdin(std::process::Stdio::null());
    hypertk::core::reset_mask_in_child(&mut command);
    // SAFETY: the hook runs in the forked child before `exec` and only calls `signal(2)` with `SIG_IGN`, which is
    // async-signal-safe and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            if libc::signal(libc::SIGINT, libc::SIG_IGN) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    // The child's test bounds its own waits (wait_for, the shell's start).
    let output = command.output().expect("the test binary runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The audio tiles follow PipeWire (the volume and the default set with its own tools); the output's details list both
/// sinks, the default one lit; a click on the other makes it the preferred default (`default.configured.audio.sink`);
/// a click on the slider sets the default sink's volume.
fn audio(rig: &mut Rig) {
    let pw = &rig.pipewire;
    // A linear 0.125 on both channels: Quickshell's (cubic) volume 0.5.
    pw.set_volume("test-sink", 0.125);
    rig.expect_tile(
        "audio_output",
        ["volume_up", "Audio output", "50% · Test Sink", "on"],
    );
    pw.set_volume("test-sink", 0.001);
    // cbrt(0.001) = 0.1: under half.
    rig.expect_tile(
        "audio_output",
        ["volume_down", "Audio output", "10% · Test Sink", "on"],
    );
    pw.set_default("default.audio.sink", "test-sink-2");
    rig.expect_tile(
        "audio_output",
        ["volume_up", "Audio output", "100% · Second Sink", "on"],
    );
    pw.set_default("default.audio.sink", "test-sink");
    rig.expect_tile(
        "audio_output",
        ["volume_down", "Audio output", "10% · Test Sink", "on"],
    );

    // The details: the slider, then the two sinks, the default lit.
    rig.open_details("audio_output");
    let lit = baseline_dark("primaryContainer");
    let other = baseline_dark("surfaceContainerHighest");
    let shot = rig.shot();
    let chosen = rig.rows(&shot, lit);
    let others = rig.rows(&shot, other);
    assert_eq!(chosen.len(), 1, "the default sink's row lit: {chosen:?}");
    assert!(!others.is_empty(), "the other sink's row");
    // The other sink's row is below the lit one (the default first).
    let second = *others
        .iter()
        .find(|row| row.y > chosen[0].y)
        .unwrap_or_else(|| panic!("a row under the lit one: {others:?} {chosen:?}"));
    rig.click_at(second.centre());
    assert!(
        wait_for(Duration::from_secs(10), || {
            rig.pipewire
                .default_metadata("default.configured.audio.sink")
                .is_some_and(|value| value.to_string().contains("test-sink-2"))
        }),
        "default.configured.audio.sink: {:?}\n{}",
        rig.pipewire
            .default_metadata("default.configured.audio.sink"),
        rig.log()
    );

    // The slider: above the first row (8 dp apart); a click a quarter along it sets the volume (and unmutes).
    let first = chosen[0];
    let before = rig
        .pipewire
        .volumes("test-sink")
        .expect("test-sink's volumes");
    let y = f64::from(first.y) - f64::from(rig.px(8.0)) - f64::from(rig.px(14.0));
    let x = f64::from(first.x) + f64::from(first.width) * 0.75;
    rig.click_at((x, y));
    let mut after = before.clone();
    assert!(
        wait_for(Duration::from_secs(10), || {
            after = rig.pipewire.volumes("test-sink").unwrap_or_default();
            after.0 != before.0
        }),
        "the slider set no volume: {before:?}\n{}",
        rig.log()
    );
    assert!(!after.1, "unmuted");
    // The tile follows the volume PipeWire reports (cubic mean of the channels).
    let mean = after.0.iter().sum::<f64>() / after.0.len() as f64;
    let percent = (mean.cbrt() * 100.0).round();
    let row = tiles()
        .into_iter()
        .find(|tile| tile[0] == "audio_output")
        .unwrap();
    assert!(
        wait_for(Duration::from_secs(10), || {
            tiles()
                .into_iter()
                .find(|tile| tile[0] == "audio_output")
                .is_some_and(|tile| tile[3] == format!("{percent}% · Test Sink"))
        }),
        "{row:?} for a volume of {mean} (linear)"
    );
    close_details();
}

/// Printers: the printing one lit; a click on the pause button of the idle printer runs `cupsdisable`.
fn printers(rig: &mut Rig) {
    rig.open_details("printers");
    let shot = rig.shot();
    let lit = rig.rows(&shot, baseline_dark("primaryContainer"));
    // Lab-Color is printing.
    assert_eq!(lit.len(), 1, "the printing printer lit: {lit:?}");
    // Office_Laser, its job, Lab-Color's job, Old: the other rows.
    let others = rig.rows(&shot, baseline_dark("surfaceContainerHighest"));
    assert!(others.len() >= 2, "{others:?}");
    // The first row is Office_Laser: its first trailing button (Pause) is two buttons from the end, the first button
    // at the row's end minus 12 dp margin; the buttons are 40 dp (pointer) and 4 dp apart. Click the left one's centre.
    let first = others[0];
    let end = f64::from(first.x + first.width) - f64::from(rig.px(12.0));
    let button = f64::from(rig.px(40.0)).max(1.0);
    let spacing = f64::from(rig.px(4.0));
    let pause = (end - button - spacing - button / 2.0, first.centre().1);
    rig.click_at(pause);
    let programs = rig.programs.clone();
    if !wait_for(Duration::from_secs(5), || {
        !program_log(&programs, "cupsdisable").is_empty()
    }) {
        // The Pause button is the only one when the printer has no job left: the row's last button.
        rig.click_at((end - button / 2.0, first.centre().1));
    }
    assert!(
        wait_for(Duration::from_secs(10), || {
            !program_log(&programs, "cupsdisable").is_empty()
                || !program_log(&programs, "cancel").is_empty()
        }),
        "no CUPS action ran\n{}",
        rig.log()
    );
    close_details();
}

/// Disk usage: two disks, `/` chosen (lit) and `/data` 95 % full with an `error` gauge; a click chooses `/data`.
fn disk_usage(rig: &mut Rig) {
    rig.open_details("diskusage");
    let shot = rig.shot();
    let lit = rig.rows(&shot, baseline_dark("primaryContainer"));
    assert_eq!(lit.len(), 1, "the chosen disk lit: {lit:?}");
    let others = rig.rows(&shot, baseline_dark("surfaceContainerHighest"));
    assert_eq!(others.len(), 1, "the other disk: {others:?}");
    let error = count_colour(&shot, others[0], baseline_dark("error"));
    let stroke = rig.px(2.5).max(1);
    assert!(
        error as u32 > stroke * rig.px(20.0),
        "the nearly full disk's gauge: {error} px"
    );
    rig.click_at(others[0].centre());
    rig.expect_tile("diskusage", ["storage", "/data", "95% used", "off"]);
    close_details();
}

/// Screenshot: five modes, none lit; a row under the pointer takes its hover state layer (8 % of the row's text colour
/// over it); a click on the second (Fullscreen) closes the shade and captures `full`.
fn screenshot(rig: &mut Rig) {
    rig.open_details("screenshot");
    let shot = rig.shot();
    let row_colour = baseline_dark("surfaceContainerHighest");
    let rows = rig.rows(&shot, row_colour);
    assert_eq!(rows.len(), 5, "five modes: {rows:?}");
    assert!(
        rig.rows(&shot, baseline_dark("primaryContainer"))
            .is_empty()
    );
    // The pointer over the third row (Window): that row is drawn hovered, the other four as before. The pointer goes
    // near the row's right end: the screenshot shows the cursor under and right of the pointer, so the row's run of
    // colour left of it stays long enough to be found on every line of the row.
    let third = rows[2];
    rig.hover_at((
        f64::from(third.x + third.width) - f64::from(rig.px(16.0)),
        third.centre().1,
    ));
    std::thread::sleep(Duration::from_millis(400));
    let hovered_shot = rig.shot();
    let hovered_colour = blend(row_colour, baseline_dark("onSurface"), 0.08);
    let plain = rig.rows(&hovered_shot, row_colour);
    let hovered = rig.rows(&hovered_shot, hovered_colour);
    assert_eq!(
        plain,
        [rows[0], rows[1], rows[3], rows[4]],
        "the rows not under the pointer"
    );
    assert_eq!(hovered.len(), 1, "the hovered row: {hovered:?}");
    assert_eq!(
        (hovered[0].y, hovered[0].height),
        (rows[2].y, rows[2].height),
        "the hovered row is the third: {hovered:?} {rows:?}"
    );
    // Off the rows again: all five in their colour.
    rig.park_pointer();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        rig.rows(&rig.shot(), row_colour),
        rows,
        "the rows with the pointer off them"
    );
    rig.click_at(rows[1].centre());
    rig.expect_shade_closed();
    let programs = rig.programs.clone();
    assert!(
        wait_for(Duration::from_secs(10), || program_log(&programs, "dms")
            .contains(&"screenshot full".to_owned())),
        "{:?}\n{}",
        program_log(&programs, "dms"),
        rig.log()
    );
}

/// Color picker: "Choose color" (filled `primary`) closes the shade and picks; the colour is remembered and shown as a
/// swatch in the details.
fn color_picker(rig: &mut Rig) {
    rig.open_quick_settings();
    rig.open_details("colorpicker");
    let shot = rig.shot();
    let shade = rig.shade_box();
    let button = colour_box(&shot, shade, baseline_dark("primary")).expect("the filled button");
    rig.click_at(button.centre());
    rig.expect_shade_closed();
    let programs = rig.programs.clone();
    assert!(
        wait_for(Duration::from_secs(10), || {
            program_log(&programs, "dms").contains(&"color pick -a --hex --raw -l".to_owned())
        }),
        "{:?}",
        program_log(&programs, "dms")
    );
    rig.open_quick_settings();
    rig.expect_tile(
        "colorpicker",
        ["colorize", "Color picker", "#3366cc", "off"],
    );
    rig.open_details("colorpicker");
    let shot = rig.shot();
    let swatch = count_colour(&shot, rig.shade_box(), [0x33, 0x66, 0xcc]);
    let side = rig.px(20.0);
    assert!(swatch as u32 > side * side, "the swatch: {swatch} px");
    close_details();
}

/// Screen record: "No audio" chosen (lit); Start counts down in the tile, closes the shade and starts the recorder on
/// the shade's output; Stop in the details ends it (SIGINT) and the file is saved.
fn screen_record(rig: &mut Rig) {
    rig.open_quick_settings();
    rig.open_details("screenrecord");
    let shot = rig.shot();
    let lit = rig.rows(&shot, baseline_dark("primaryContainer"));
    assert_eq!(lit.len(), 1, "No audio chosen: {lit:?}");
    let shade = rig.shade_box();
    let start = colour_box(&shot, shade, baseline_dark("primary")).expect("the Start button");
    rig.click_at(start.centre());
    rig.expect_tile(
        "screenrecord",
        ["screen_record", "Screen record", "3...", "on"],
    );
    rig.expect_shade_closed();
    let programs = rig.programs.clone();
    assert!(
        wait_for(Duration::from_secs(10), || !program_log(
            &programs, "recorder"
        )
        .is_empty()),
        "the recorder did not start\n{}",
        rig.log()
    );
    let line = program_log(&programs, "recorder")[0].clone();
    assert!(
        line.starts_with(&format!("-o {} -f ", rig.screen)),
        "{line}"
    );
    assert!(
        line.contains("/Screen recording ") && line.ends_with(".mp4"),
        "{line}"
    );
    rig.open_quick_settings();
    rig.expect_tile(
        "screenrecord",
        ["screen_record", "Screen record", "Stop", "on"],
    );
    rig.open_details("screenrecord");
    // While it records the tile toggles, so the title row has its switch (QsDetailsHost.qml), a `primary` track too:
    // the Stop button is the lowest `primary` band at least 80 logical px wide (the switch is 52 dp; the band above or
    // below the button's label, 6 px high at least). Looked for on settled screenshots (the details open with the
    // switch and the button still changing colour), for at most 10 s.
    let find_stop = || {
        bands(
            &rig.settled_shot(),
            rig.shade_box(),
            baseline_dark("primary"),
            rig.px(80.0),
            rig.px(6.0),
        )
        .last()
        .copied()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stop = find_stop();
    while stop.is_none() && Instant::now() < deadline {
        stop = find_stop();
    }
    let stop = stop.unwrap_or_else(|| {
        let path = rig.shell.dir.join("stop-button.png");
        rig.shot().save(&path);
        panic!(
            "the Stop button (screenshot {})\n{}",
            path.display(),
            rig.log()
        )
    });
    rig.click_at(stop.centre());
    rig.expect_tile(
        "screenrecord",
        ["screen_record", "Screen record", "Start", "off"],
    );
    let file = line.split(" -f ").nth(1).unwrap().to_owned();
    assert!(Path::new(&file).is_file(), "{file}");
    assert!(
        wait_for(Duration::from_secs(5), || rig
            .log()
            .contains(&format!("screen record: saved {file}"))),
        "{}",
        rig.log()
    );
    close_details();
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
