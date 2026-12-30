// hyper-shell, no QML counterpart: rig tests of the shell's idle policy (docs/SHELL-P5.md sections 10 and 16): with
// short timeouts the policy dims (the `hyper-shell:idle-fade` overlays), turns the displays off through the compositor
// (Host::set_output_power) and wakes on input from `hypertk-pointer`; Keep awake and an org.freedesktop.ScreenSaver
// inhibitor hold everything; the suspend stage reaches a fake logind on the shell's private system bus; the lock stage
// asks the lock screen (no Lock module here: only the log says so, the rig's session is never locked); the dim's
// overlays follow screens that come and go (headless outputs made with `hyperctl output create headless`).
//
// Run: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1, with HYPERTK_RIG_HYPERCTL
// set (every shell start is a rig of its own, tests/common); the helper program as `HYPERTK_POINTER`. The settings
// are written into the test's hyper-shell.lua (`common::set_shell_settings`) before the start, and later ones while the
// shell runs: every change applies at once and re-arms the stages.
//
// Owner: idle-policy.

mod common;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hypertk::gvariant::ToVariant;
use serde_json::Value;

/// Polls `condition` every 50 ms until it holds or `timeout` passes.
fn wait_for(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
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

/// The shell with `modules` (and an empty gamepad tree), its idle settings `keys` written into the test's files before
/// the start.
fn start(modules: &str, keys: &[(&str, KeyValue)]) -> common::RunningShell {
    let dir = common::test_dir("rig-idle");
    write_in(&dir, keys);
    let gamepads = dir.join("gamepads");
    std::fs::create_dir_all(&gamepads).expect("the empty gamepad tree");
    let gamepads = gamepads.display().to_string();
    common::start_shell_in(
        &dir,
        &[
            ("HYPER_SHELL_MODULES", modules),
            ("HYPER_SHELL_GAMEPAD_ROOT", &gamepads),
        ],
        Duration::from_secs(30),
    )
}

#[derive(Clone, Copy)]
enum KeyValue {
    U(u32),
    B(bool),
}

/// Writes keys (the former dconf paths `idle/<key>` or a key of org.hyperde.shell, under /org/hyperde/shell/) into the
/// test's hyper-shell.lua (or the state file, for a state key).
fn write(shell: &common::RunningShell, keys: &[(&str, KeyValue)]) {
    write_in(&shell.dir, keys);
}

/// [`write`] into the settings files of the test's directory (also before its shell starts).
fn write_in(dir: &std::path::Path, keys: &[(&str, KeyValue)]) {
    let ids: Vec<String> = keys
        .iter()
        .map(|(key, _)| format!("/org/hyperde/shell/{key}"))
        .collect();
    let keys: Vec<(&str, hypertk::gvariant::Variant)> = ids
        .iter()
        .zip(keys)
        .map(|(id, (_, value))| {
            let variant = match value {
                KeyValue::U(value) => value.to_variant(),
                KeyValue::B(value) => value.to_variant(),
            };
            (id.as_str(), variant)
        })
        .collect();
    common::set_shell_settings(dir, &keys);
}

/// Every stage off but those given: no fade, no screensaver timeout, nothing else.
fn quiet(extra: &[(&'static str, KeyValue)]) -> Vec<(&'static str, KeyValue)> {
    let mut keys = vec![
        ("idle/fade-seconds", KeyValue::U(0)),
        ("idle/screensaver-ac", KeyValue::U(0)),
        ("idle/dim-ac", KeyValue::U(0)),
        ("idle/lock-ac", KeyValue::U(0)),
        ("idle/displays-off-ac", KeyValue::U(0)),
        ("idle/suspend-ac", KeyValue::U(0)),
    ];
    for (key, value) in extra {
        keys.retain(|(name, _)| name != key);
        keys.push((key, *value));
    }
    keys
}

/// `idle status` as JSON.
fn status() -> Value {
    let (code, text) = common::ipc(&["idle", "status"]);
    assert_eq!(code, 0, "idle status: {text}");
    serde_json::from_str(text.trim())
        .unwrap_or_else(|error| panic!("idle status {text:?}: {error}"))
}

fn has_overlay() -> bool {
    common::layers()
        .iter()
        .any(|layer| layer.namespace == "hyper-shell:idle-fade")
}

/// `hypertk-pointer` moving on the first output, `moves` times 200 ms apart (a child, reaped by the caller).
fn pointer_moves(moves: usize) -> Child {
    let monitor = common::monitors()
        .into_iter()
        .next()
        .expect("a monitor in the rig");
    let name = monitor["name"].as_str().unwrap_or("HTK-1").to_owned();
    let scale = monitor["scale"].as_f64().unwrap_or(1.0);
    let logical = |key: &str| (monitor[key].as_f64().unwrap_or(0.0) / scale).round();
    let (width, height) = (logical("width"), logical("height"));
    let mut command = crate::common::rig_command(common::hypertk_program(
        "hypertk-pointer",
        "HYPERTK_POINTER",
    ));
    command
        .args(["--output", &name, "--extent"])
        .args([width.to_string(), height.to_string()]);
    for index in 0..moves {
        let x = (width / 2.0 + if index % 2 == 0 { 40.0 } else { -40.0 }).round();
        command
            .args(["move", &x.to_string(), &(height / 2.0).round().to_string()])
            .args(["wait", "200"]);
    }
    command.spawn().expect("hypertk-pointer runs")
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn dim_then_displays_off_then_input_wakes() {
    let shell = start(
        "Idle",
        &quiet(&[
            ("idle/dim-ac", KeyValue::U(1)),
            ("idle/displays-off-ac", KeyValue::U(3)),
        ]),
    );
    assert!(
        wait_for(Duration::from_secs(3), has_overlay),
        "no hyper-shell:idle-fade within 3 s: {}\n{}",
        status(),
        shell.log_text()
    );
    assert_eq!(status()["dimmed"], true);
    // The displays go off: HyperWM's dpmsStatus, or, where the nested backend keeps it true, the log.
    let mut by = "";
    let off = wait_for(Duration::from_secs(6), || {
        if common::monitors()
            .iter()
            .all(|monitor| monitor["dpmsStatus"] == Value::Bool(false))
        {
            by = "dpmsStatus";
            true
        } else if shell.log_text().contains("idle: displays off") {
            by = "the log";
            status()["displays_off"] == true
        } else {
            false
        }
    });
    assert!(
        off,
        "the displays did not go off: {}\n{}",
        status(),
        shell.log_text()
    );
    println!("the displays went off, seen in {by}");
    assert_eq!(status()["state"], "displays-off");
    assert!(
        wait_for(Duration::from_secs(2), || !has_overlay()),
        "the dim goes with the displays"
    );
    // The wake watch idles after a second without input; then a motion wakes.
    sleep(Duration::from_millis(1500));
    let mut pointer = pointer_moves(25);
    let woken = wait_for(Duration::from_secs(4), || status()["displays_off"] == false);
    let overlay_gone = woken && !has_overlay();
    let _ = pointer.wait();
    assert!(
        woken,
        "input did not wake the displays: {}\n{}",
        status(),
        shell.log_text()
    );
    assert!(overlay_gone, "the overlay is gone while input comes");
    assert!(shell.log_text().contains("idle: displays on"));
    if by == "dpmsStatus" {
        assert!(
            wait_for(Duration::from_secs(3), || common::monitors()
                .iter()
                .all(|monitor| monitor["dpmsStatus"] == Value::Bool(true))),
            "dpmsStatus back on"
        );
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn keep_awake_holds_everything() {
    let shell = start(
        "Idle",
        &[
            vec![("keep-awake", KeyValue::B(true))],
            quiet(&[
                ("idle/dim-ac", KeyValue::U(1)),
                ("idle/displays-off-ac", KeyValue::U(2)),
            ]),
        ]
        .concat(),
    );
    assert!(
        wait_for(Duration::from_secs(3), || status()["inhibited"] == true),
        "{}",
        status()
    );
    assert_eq!(status()["inhibitors"][0]["source"], "keep-awake");
    assert_eq!(status()["watches"], serde_json::json!([]));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        assert!(
            !has_overlay(),
            "an overlay while Keep awake is on: {}",
            shell.log_text()
        );
        sleep(Duration::from_millis(200));
    }
    assert_eq!(status()["displays_off"], false);
    // Off again: the stages are armed and dim.
    write(&shell, &[("keep-awake", KeyValue::B(false))]);
    assert!(
        wait_for(Duration::from_secs(4), has_overlay),
        "no dim after Keep awake: {}",
        status()
    );
}

/// org.freedesktop.ScreenSaver's `Inhibit` on the rig's session bus, retried until the shell serves it.
fn inhibit(connection: &zbus::blocking::Connection) -> u32 {
    let mut last = String::new();
    let served = wait_for(Duration::from_secs(10), || {
        match connection.call_method(
            Some("org.freedesktop.ScreenSaver"),
            "/org/freedesktop/ScreenSaver",
            Some("org.freedesktop.ScreenSaver"),
            "Inhibit",
            &("rig", "video playing"),
        ) {
            Ok(reply) => {
                last = reply
                    .body()
                    .deserialize::<u32>()
                    .map(|c| c.to_string())
                    .unwrap_or_default();
                true
            }
            Err(error) => {
                last = error.to_string();
                false
            }
        }
    });
    assert!(served, "Inhibit: {last}");
    last.parse().expect("a cookie")
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_dbus_inhibitor_holds_everything() {
    let shell = start("Idle", &quiet(&[]));
    let address = crate::common::rig_bus();
    let connection = zbus::blocking::connection::Builder::address(address.as_str())
        .expect("the rig's bus address")
        .build()
        .expect("a connection to the rig's bus");
    let cookie = inhibit(&connection);
    assert!(cookie >= 1);
    assert!(
        wait_for(Duration::from_secs(3), || status()["inhibited"] == true),
        "{}",
        status()
    );
    assert_eq!(
        status()["inhibitors"],
        serde_json::json!([{"app": "rig", "reason": "video playing", "source": "screensaver-dbus"}])
    );
    write(&shell, &quiet(&[("idle/dim-ac", KeyValue::U(1))]));
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(3) {
        assert!(!has_overlay(), "an overlay while inhibited");
        sleep(Duration::from_millis(200));
    }
    connection
        .call_method(
            Some("org.freedesktop.ScreenSaver"),
            "/org/freedesktop/ScreenSaver",
            Some("org.freedesktop.ScreenSaver"),
            "UnInhibit",
            &(cookie,),
        )
        .expect("UnInhibit");
    assert!(
        wait_for(Duration::from_secs(4), has_overlay),
        "no dim after UnInhibit: {}\n{}",
        status(),
        shell.log_text()
    );
    assert!(
        shell
            .log_text()
            .contains("idle: inhibited by screensaver-dbus (rig: video playing)")
    );
    assert!(shell.log_text().contains("idle: inhibitor released"));
}

/// A fake logind manager (org.freedesktop.login1(5): `Suspend(b interactive)`, `BlockInhibited`).
struct FakeManager {
    calls: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeManager {
    #[zbus(property, name = "BlockInhibited")]
    fn block_inhibited(&self) -> String {
        String::new()
    }

    fn suspend(&self, interactive: bool) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("Suspend({interactive})"));
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn suspend_goes_to_logind() {
    // The shell's system bus is a private bus of the test (tests/common's system_bus, which the start gives as
    // DBUS_SYSTEM_BUS_ADDRESS): the fake owns logind's name there before the start, and the test holds the bus for its
    // whole length.
    let bus = crate::common::system_bus();
    let address = bus.address().to_owned();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let logind = zbus::blocking::connection::Builder::address(address.as_str())
        .expect("the system bus's address")
        .serve_at(
            "/org/freedesktop/login1",
            FakeManager {
                calls: calls.clone(),
            },
        )
        .expect("the fake manager")
        .name("org.freedesktop.login1")
        .expect("logind's name")
        .build()
        .expect("the fake logind");
    let shell = start(
        "Idle",
        &quiet(&[
            ("idle/suspend-ac", KeyValue::U(2)),
            ("idle/lock-before-suspend", KeyValue::B(false)),
        ]),
    );
    assert!(
        wait_for(Duration::from_secs(8), || calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call == "Suspend(false)")),
        "the fake saw {:?}: {}\n{}",
        calls.lock().unwrap(),
        status(),
        shell.log_text()
    );
    assert!(shell.log_text().contains("idle: suspend (suspend)"));
    drop(shell);
    drop(logind);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_lock_is_requested_after_its_timeout() {
    let shell = start("Idle", &quiet(&[("idle/lock-ac", KeyValue::U(1))]));
    assert!(
        wait_for(Duration::from_secs(5), || shell
            .log_text()
            .contains("idle: lock requested")),
        "{}\n{}",
        status(),
        shell.log_text()
    );
    assert_eq!(
        status()["locked"],
        false,
        "the rig's session is never locked"
    );
}

/// `hyperctl ARGS` in the rig (its program from `HYPERTK_RIG_HYPERCTL`, else `PATH`), with only the rig's variables.
fn hyperctl(args: &[&str]) -> String {
    let program = std::env::var_os("HYPERTK_RIG_HYPERCTL")
        .filter(|program| !program.is_empty())
        .map_or_else(|| PathBuf::from("hyperctl"), PathBuf::from);
    let output = Command::new(program)
        .args(args)
        .env_clear()
        .envs(crate::common::passed_env().into_iter().filter(|(name, _)| {
            matches!(
                name.to_str(),
                Some("PATH" | "XDG_RUNTIME_DIR" | "HYPERWM_INSTANCE_SIGNATURE" | "WAYLAND_DISPLAY")
            )
        }))
        .stdin(Stdio::null())
        .output()
        .expect("hyperctl runs");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// The monitors' names, sorted.
fn monitor_names() -> Vec<String> {
    let mut names: Vec<String> = common::monitors()
        .iter()
        .filter_map(|monitor| monitor["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    names
}

/// The outputs that show a `hyper-shell:idle-fade` overlay, sorted.
fn overlay_outputs() -> Vec<String> {
    let mut outputs: Vec<String> = common::layers()
        .into_iter()
        .filter(|layer| layer.namespace == "hyper-shell:idle-fade")
        .map(|layer| layer.output)
        .collect();
    outputs.sort();
    outputs
}

/// A headless output of the rig's HyperWM for the length of a test (removed when dropped, also when the test fails).
struct ExtraOutput {
    name: &'static str,
}

impl ExtraOutput {
    fn create(name: &'static str) -> ExtraOutput {
        let answer = hyperctl(&["output", "create", "headless", name]);
        let output = ExtraOutput { name };
        assert!(
            wait_for(Duration::from_secs(5), || monitor_names()
                .iter()
                .any(|monitor| monitor == name)),
            "hyperctl output create headless {name}: {answer}"
        );
        output
    }
}

impl Drop for ExtraOutput {
    fn drop(&mut self) {
        // A stopped shell's rig is gone with its outputs.
        if !common::shell_runs() {
            return;
        }
        hyperctl(&["output", "remove", self.name]);
        let name = self.name;
        wait_for(Duration::from_secs(5), || {
            !monitor_names().iter().any(|monitor| monitor == name)
        });
    }
}

/// docs/SHELL-P5.md section 10: the dim and fade overlays are one `LayerWindow` per screen while shown; a screen that
/// appears during the dim gets one, a screen that goes loses its window (made anew when a screen of the same name
/// comes back).
#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell --test rig_idle -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_dim_overlays_follow_screens_that_come_and_go() {
    const EXTRA: &str = "HTK-IDLE-EXTRA";
    let shell = start("Idle", &quiet(&[("idle/dim-ac", KeyValue::U(1))]));
    let outputs = monitor_names();
    assert!(
        wait_for(Duration::from_secs(4), || overlay_outputs() == outputs),
        "no overlay on every output {outputs:?}: {:?} {}\n{}",
        overlay_outputs(),
        status(),
        shell.log_text()
    );
    assert_eq!(status()["dimmed"], true);
    let mut with_extra = outputs.clone();
    with_extra.push(EXTRA.to_owned());
    with_extra.sort();
    let extra = ExtraOutput::create(EXTRA);
    assert!(
        wait_for(Duration::from_secs(5), || overlay_outputs() == with_extra),
        "the new screen got no overlay: {:?} {}\n{}",
        overlay_outputs(),
        status(),
        shell.log_text()
    );
    assert_eq!(status()["dimmed"], true, "still dimmed");
    drop(extra);
    assert!(
        wait_for(Duration::from_secs(5), || overlay_outputs() == outputs),
        "{:?}",
        overlay_outputs()
    );
    // The same name again: a new window (the gone screen's was dropped, not kept under its name).
    let extra = ExtraOutput::create(EXTRA);
    assert!(
        wait_for(Duration::from_secs(5), || overlay_outputs() == with_extra),
        "the screen that came back got no overlay: {:?} {}\n{}",
        overlay_outputs(),
        status(),
        shell.log_text()
    );
    drop(extra);
    assert!(
        !shell.log_text().contains("idle: the overlay on"),
        "{}",
        shell.log_text()
    );
}
