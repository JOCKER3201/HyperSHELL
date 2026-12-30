// hyper-shell, no QML counterpart: what p2-osd-power-tray-dialogs' rig tests share (tests/rig_osd_power_tray.rs and
// tests/rig_dialogs.rs): the fake services and the private PipeWire, the rig's monitors and layers, the virtual
// pointer and keyboard (`hypertk-pointer`, `hypertk-keyboard`), the fake polkit helper, and the dev IPC's dialog
// state.
//
// Owner: p2-osd-power-tray-dialogs.

#![allow(
    dead_code,
    reason = "shared by tests/rig_osd_power_tray.rs and tests/rig_dialogs.rs, each of which uses a part"
)]

pub mod fake_services;
pub mod pipewire;

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::common;

/// The input devices the shell is told it has (its profile does not depend on the rig's devices).
pub const INPUT: &str =
    r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

/// Polls `condition` every 50 ms until it holds or `timeout` passes.
pub fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        sleep(Duration::from_millis(50));
    }
}

/// A monitor as `hyperctl monitors -j` reports it.
#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub width: f64,
    pub height: f64,
    pub physical_width: f64,
    pub physical_height: f64,
    pub scale: f64,
    pub focused: bool,
}

impl Monitor {
    pub fn logical(&self) -> (f64, f64) {
        (self.width / self.scale, self.height / self.scale)
    }
}

pub fn monitors() -> Vec<Monitor> {
    common::monitors()
        .iter()
        .map(|m| Monitor {
            name: m["name"].as_str().unwrap_or_default().to_owned(),
            width: m["width"].as_f64().unwrap_or(0.0),
            height: m["height"].as_f64().unwrap_or(0.0),
            physical_width: m["physicalWidth"].as_f64().unwrap_or(0.0),
            physical_height: m["physicalHeight"].as_f64().unwrap_or(0.0),
            scale: m["scale"].as_f64().unwrap_or(1.0),
            focused: m["focused"].as_bool().unwrap_or(false),
        })
        .collect()
}

/// The monitor HyperWM has the focus on (`ShellState::focused_screen()`).
pub fn focused_monitor() -> Monitor {
    let all = monitors();
    all.iter()
        .find(|monitor| monitor.focused)
        .or(all.first())
        .cloned()
        .expect("a monitor")
}

/// The mapped layer surfaces of a namespace.
pub fn layers_of(namespace: &str) -> Vec<common::LayerInfo> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.namespace == namespace)
        .collect()
}

/// A program HyperTK builds (`$variable`, else the test's own or HyperTK's target directory:
/// `common::hypertk_program`).
fn hypertk_program(name: &str, variable: &str) -> PathBuf {
    common::hypertk_program(name, variable)
}

/// Pointer steps on a monitor (`hypertk-pointer --output NAME --extent W H STEPS...`).
pub fn pointer(monitor: &Monitor, steps: &[&str]) {
    let (width, height) = monitor.logical();
    let status = crate::common::rig_command(hypertk_program("hypertk-pointer", "HYPERTK_POINTER"))
        .args(["--output", &monitor.name, "--extent"])
        .args([width.round().to_string(), height.round().to_string()])
        .args(steps)
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A left click at a point of a monitor (logical px).
pub fn click(monitor: &Monitor, (x, y): (f64, f64)) {
    let (x, y) = (x.round().to_string(), y.round().to_string());
    // The virtual pointer needs a moment to join the seat, and the seat's pointer goes away with it.
    pointer(
        monitor,
        &[
            "wait", "300", "move", &x, &y, "wait", "300", "click", "wait", "500",
        ],
    );
}

/// Keyboard steps (`hypertk-keyboard STEPS...`: `type TEXT`, `key CHORD`, `wait MS`).
pub fn keyboard(steps: &[&str]) {
    let status =
        crate::common::rig_command(hypertk_program("hypertk-keyboard", "HYPERTK_KEYBOARD"))
            .args(steps)
            .status()
            .expect("hypertk-keyboard");
    assert!(status.success(), "hypertk-keyboard: {status}");
}

/// p2-core's fake polkit helper (a Cargo example: `cargo test` builds every example).
pub fn fake_polkit_helper() -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("../debug/examples/fake_polkit_helper");
    assert!(path.is_file(), "{} missing", path.display());
    path
}

/// `hyper-shell ipc dialogs state` parsed.
pub fn dialog_state() -> Value {
    let (code, text) = common::ipc(&["dialogs", "state"]);
    assert_eq!(code, 0, "dialogs state: {text}");
    serde_json::from_str(text.trim()).unwrap_or_else(|error| panic!("{error}: {text}"))
}

/// The real uid of the test (polkit's identity for the dialog).
pub fn uid() -> u32 {
    rustix::process::getuid().as_raw()
}
