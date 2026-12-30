// hyper-shell, no QML counterpart: the rig tests of the notifications (docs/SHELL.md, "P2: tests", p2-notifications):
// notifications sent with `notify-send` on the rig's session bus (the shell's notification server), shown as pop-ups
// on the focused output and kept in the store, dismissed with the pop-up's dismiss button (a mouse dismisses with the
// button that shows while it rests on the row; only fingers swipe, and the rig's `hypertk-pointer` is a mouse), an
// action invoked, checked by pixels, by the layer list and by what the server tells the sender.
//
// Expected geometry comes from hyper-shell-logic's `density`, `profile` and `heads_up` (the verified ports of the
// QML's JS) for the rig's monitors, colours from `baseline.js` (default settings: dark, seed #6750A4). Clicks go
// through `hypertk-pointer` (`$HYPERTK_POINTER`, else HyperTK's target directory beside this workspace). The rig has
// no touch device: of the owner's newest changes (docs/NEXT-PORT.md section 4.3) it checks what a pointer shows, a
// pop-up held while the pointer rests on it.
//
// Owner: next-shade-notifications (docs/NEXT-PORT.md section 6).

mod common;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use hyper_shell_logic::core::baseline;
use hyper_shell_logic::core::density::{self, Input};
use hyper_shell_logic::core::profile::{self, Bands, Inputs};
use hyper_shell_logic::notifications::heads_up;

/// The input devices the shell is told it has.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;
/// The same for hyper-shell-logic.
const DESK: Inputs = Inputs {
    touch: false,
    pointer: true,
    keyboard: true,
    tablet_mode: false,
};
/// The pop-ups' namespace.
const NAMESPACE: &str = "hyper-shell:notifications";

/// A monitor as `hyperctl monitors -j` reports it.
#[derive(Clone, Debug)]
struct Monitor {
    name: String,
    width: f64,
    height: f64,
    physical_width: f64,
    physical_height: f64,
    scale: f64,
    focused: bool,
}

impl Monitor {
    fn logical(&self) -> (f64, f64) {
        (self.width / self.scale, self.height / self.scale)
    }
}

fn monitors() -> Vec<Monitor> {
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

/// The focused monitor (where a pop-up goes).
fn focused() -> Monitor {
    let all = monitors();
    all.iter()
        .find(|monitor| monitor.focused)
        .or(all.first())
        .cloned()
        .expect("a monitor")
}

/// Where the pop-up's card stands on a monitor: HeadsUpScreen's `cardX`, the top of the work area plus 8 dp, the
/// card's width; with `dp`.
#[derive(Clone, Copy, Debug)]
struct Card {
    x: f64,
    y: f64,
    width: f64,
    px_per_dp: f64,
    scale: f64,
}

impl Card {
    fn of(monitor: &Monitor) -> Card {
        let (width, height) = monitor.logical();
        let metrics = density::measure(&Input {
            mode_width: Some(monitor.width),
            mode_height: Some(monitor.height),
            mm_width: Some(monitor.physical_width),
            mm_height: Some(monitor.physical_height),
            logical_width: width,
            logical_height: height,
            scale: Some(monitor.scale),
            diagonal: Some(0.0),
            user_scale: Some(1.0),
        });
        let layout = profile::profile(&metrics, &DESK);
        let frame = profile::snap(layout.frame_thickness, metrics.scale);
        let bands = Bands {
            top: frame.max(layout.panel_height),
            left: frame,
            right: frame,
            bottom: frame,
        };
        let dock_edge = profile::dock_edge(width, height, None);
        let area = profile::work_area(
            width,
            height,
            &bands,
            dock_edge,
            profile::dock_strip_thickness(layout.dock_thickness, frame),
            Some(0.0),
        );
        let dp = |value: f64| profile::snap(value * metrics.px_per_dp, metrics.scale);
        let place = heads_up::layout(metrics.width_dp, area.width / metrics.px_per_dp);
        let card_width = dp(place.width);
        let x = if place.align == heads_up::Align::Center {
            area.x + (area.width - card_width) / 2.0
        } else {
            area.x + dp(place.margin)
        };
        // roomY + pad + slide, the card at rest (lift 0).
        let pad = dp(24.0);
        let slide = dp(heads_up::APPEAR_OFFSET_DP);
        let room_y = (area.y + dp(heads_up::TOP_MARGIN_DP) - pad - slide).max(0.0);
        Card {
            x: (x - pad).max(0.0) + pad,
            y: room_y + pad + slide,
            width: card_width,
            px_per_dp: metrics.px_per_dp,
            scale: metrics.scale,
        }
    }

    fn dp(&self, value: f64) -> f64 {
        profile::snap(value * self.px_per_dp, self.scale)
    }
}

/// A `#rrggbb` role of the baseline, dark.
fn baseline_dark(role: &str) -> [u8; 3] {
    let hex = baseline::ROLES
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, colours)| colours[0])
        .expect("a baseline role");
    let value = u32::from_str_radix(&hex[1..], 16).expect("a hex colour");
    [(value >> 16) as u8, (value >> 8) as u8, value as u8]
}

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

/// The pop-up layers of an output.
fn pop_ups(output: &str) -> Vec<common::LayerInfo> {
    common::layers()
        .into_iter()
        .filter(|layer| layer.output == output && layer.namespace == NAMESPACE)
        .collect()
}

/// A pixel of a screenshot at logical coordinates of a monitor.
fn pixel(shot: &(u32, u32, Vec<u8>), monitor: &Monitor, x: f64, y: f64) -> [u8; 3] {
    let (width, _, data) = shot;
    let (px, py) = (
        (x * monitor.scale).round() as u32,
        (y * monitor.scale).round() as u32,
    );
    let i = ((py * width + px) * 4) as usize;
    [data[i], data[i + 1], data[i + 2]]
}

fn distance(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap_or(0)
}

/// `notify-send ARGS` on the rig's session bus (the shell's server); its stdout.
fn notify_send(args: &[&str]) -> String {
    let output = notify_command(args).output().expect("notify-send runs");
    assert!(
        output.status.success(),
        "notify-send {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn notify_command(args: &[&str]) -> Command {
    let mut command = Command::new("notify-send");
    command
        .args(args)
        .env_clear()
        .envs(
            crate::common::passed_env()
                .into_iter()
                .filter(|(name, _)| name == "DBUS_SESSION_BUS_ADDRESS" || name == "PATH"),
        )
        .stdin(Stdio::null());
    command
}

/// The shell with the Notifications module (and what else `modules` names), once its notification server owns
/// `org.freedesktop.Notifications` (the server starts on the bus after the IPC answers).
fn start(modules: &str) -> common::RunningShell {
    let shell = common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_MODULES", modules),
        ],
        Duration::from_secs(60),
    );
    assert!(
        wait_for(Duration::from_secs(10), server_owns_its_name),
        "the notification server did not start:\n{}",
        shell.log_text()
    );
    shell
}

/// `NameHasOwner("org.freedesktop.Notifications")` on the rig's session bus.
fn server_owns_its_name() -> bool {
    let address = crate::common::rig_bus();
    let output = Command::new("dbus-send")
        .arg(format!("--bus={address}"))
        .args([
            "--print-reply",
            "--dest=org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus.NameHasOwner",
            "string:org.freedesktop.Notifications",
        ])
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "PATH"))
        .stdin(Stdio::null())
        .output()
        .expect("dbus-send runs");
    String::from_utf8_lossy(&output.stdout).contains("boolean true")
}

/// `ipc notifications count`.
fn count() -> i64 {
    let (code, text) = common::ipc(&["notifications", "count"]);
    assert_eq!(code, 0, "ipc notifications count: {text}");
    text.trim().parse().unwrap_or(-1)
}

/// `hypertk-pointer`: `$HYPERTK_POINTER`, else HyperTK's target directory beside this workspace.
fn pointer_program() -> PathBuf {
    if let Some(path) = std::env::var_os("HYPERTK_POINTER").filter(|path| !path.is_empty()) {
        return PathBuf::from(path);
    }
    let hypertk_target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../hypertk/target");
    let candidates = [
        hypertk_target.join("debug/hypertk-pointer"),
        hypertk_target.join("release/hypertk-pointer"),
    ];
    candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "{} missing: build it in HyperTK (cargo build -p hypertk-demo --bin hypertk-pointer) or set \
                 HYPERTK_POINTER",
                candidates[0].display()
            )
        })
}

/// The pointer rests on a point of the monitor, then clicks it.
fn hover_and_click(monitor: &Monitor, (x, y): (f64, f64)) {
    let (width, height) = monitor.logical();
    let status = crate::common::rig_command(pointer_program())
        .args(["--output", &monitor.name, "--extent"])
        .args([width.round().to_string(), height.round().to_string()])
        .args([
            "wait",
            "300",
            "move",
            &x.round().to_string(),
            &y.round().to_string(),
        ])
        // The dismiss button fades in (120 ms) while the pointer rests on the card.
        .args(["wait", "600", "click", "wait", "1000"])
        .status()
        .expect("hypertk-pointer");
    assert!(status.success(), "hypertk-pointer: {status}");
}

/// A fixture of the notifications' tests.
fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/p2-notifications")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_notification_pops_up_on_the_focused_output_for_five_seconds() {
    let shell = start("Notifications");
    let monitor = focused();
    assert!(pop_ups(&monitor.name).is_empty());
    let sent = Instant::now();
    notify_send(&["-a", "RigApp", "Title", "Body"]);
    assert!(
        wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
            .is_empty()),
        "no pop-up on {}:\n{}",
        monitor.name,
        shell.log_text()
    );
    // One window over the whole output, in the overlay layer; only on the focused output.
    let layers = pop_ups(&monitor.name);
    assert_eq!(layers.len(), 1);
    let (width, height) = monitor.logical();
    assert_eq!(layers[0].level, 3);
    assert_eq!(
        (layers[0].w, layers[0].h),
        (width.round() as i32, height.round() as i32)
    );
    for other in monitors().iter().filter(|other| other.name != monitor.name) {
        assert!(
            pop_ups(&other.name).is_empty(),
            "a pop-up on {}",
            other.name
        );
    }
    assert_eq!(count(), 1);
    // After its 220 ms slide: the card's surface (surfaceContainerHigh) at its place, above it the output's own.
    sleep(Duration::from_millis(800));
    let card = Card::of(&monitor);
    let shot = common::screenshot(&monitor.name);
    let surface = baseline_dark("surfaceContainerHigh");
    let inside = pixel(
        &shot,
        &monitor,
        card.x + card.width / 2.0,
        card.y + card.dp(4.0),
    );
    assert!(
        distance(inside, surface) <= 3,
        "the card at ({}, {}) w {}: {inside:?} against {surface:?}",
        card.x,
        card.y,
        card.width
    );
    let left_edge = pixel(
        &shot,
        &monitor,
        card.x + card.dp(30.0),
        card.y + card.dp(1.0),
    );
    let outside = pixel(
        &shot,
        &monitor,
        card.x - card.dp(2.0),
        card.y + card.dp(36.0),
    );
    assert!(
        distance(left_edge, surface) <= 3
            || distance(left_edge, baseline_dark("surfaceContainerHighest")) <= 3
    );
    assert!(
        distance(outside, surface) > 3,
        "left of the card: {outside:?}"
    );
    // It goes after 5 s (and 160 ms to slide out), and stays in the store.
    let shown_for = sent.elapsed();
    assert!(shown_for < Duration::from_millis(4500), "{shown_for:?}");
    sleep(Duration::from_millis(4500) - shown_for);
    assert_eq!(pop_ups(&monitor.name).len(), 1, "still up before its 5 s");
    assert!(
        wait_for(Duration::from_secs(2), || pop_ups(&monitor.name).is_empty()),
        "the pop-up stayed past 5 s"
    );
    assert_eq!(count(), 1);
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_critical_notification_stays_until_dismissed() {
    let shell = start("Notifications");
    let monitor = focused();
    // The server's signal for the sender: NotificationClosed with reason 2 (dismissed by the user).
    let mut monitor_bus = Command::new("dbus-monitor")
        .arg("--address")
        .arg(crate::common::rig_bus())
        .arg("type='signal',interface='org.freedesktop.Notifications',member='NotificationClosed'")
        .env_clear()
        .envs(std::env::vars_os().filter(|(name, _)| name == "PATH"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("dbus-monitor runs");
    sleep(Duration::from_millis(300));
    let id = notify_send(&["-p", "-u", "critical", "-a", "RigApp", "Alarm", "Wake up"]);
    let id: u32 = id.trim().parse().expect("the notification's id");
    assert!(wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
        .is_empty()));
    sleep(Duration::from_secs(7));
    assert_eq!(
        pop_ups(&monitor.name).len(),
        1,
        "a critical pop-up has no timeout"
    );
    // A critical card's icon circle is tinted with the error colour.
    let card = Card::of(&monitor);
    let shot = common::screenshot(&monitor.name);
    let circle = pixel(
        &shot,
        &monitor,
        card.x + card.dp(16.0) + card.dp(4.0),
        card.y + card.dp(34.0),
    );
    let surface = baseline_dark("surfaceContainerHigh");
    assert!(
        distance(circle, surface) > 3,
        "the tinted circle: {circle:?}"
    );
    // The dismiss button, 22 dp, 8 dp from the card's top and end, shows while the pointer rests on the card.
    let button = (
        card.x + card.width - card.dp(8.0) - card.dp(11.0),
        card.y + card.dp(8.0) + card.dp(11.0),
    );
    hover_and_click(&monitor, button);
    assert!(
        wait_for(Duration::from_secs(3), || count() == 0),
        "not dismissed:\n{}",
        shell.log_text()
    );
    assert!(wait_for(Duration::from_secs(2), || pop_ups(&monitor.name).is_empty()));
    sleep(Duration::from_millis(500));
    let _ = monitor_bus.kill();
    let _ = monitor_bus.wait();
    let mut said = String::new();
    monitor_bus
        .stdout
        .take()
        .expect("dbus-monitor's output")
        .read_to_string(&mut said)
        .expect("dbus-monitor's output");
    let closed: Vec<&str> = said
        .split("signal ")
        .filter(|message| message.contains("NotificationClosed"))
        .collect();
    assert!(
        closed.iter().any(
            |message| message.contains(&format!("uint32 {id}")) && message.contains("uint32 2")
        ),
        "no NotificationClosed({id}, 2): {said}"
    );
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn an_action_of_the_pop_up_is_invoked() {
    let shell = start("Notifications");
    let monitor = focused();
    // notify-send waits for the action and prints its name.
    let mut sender = notify_command(&["-A", "reply=Reply", "-a", "RigApp", "Message", "Hello"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("notify-send runs");
    assert!(
        wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
            .is_empty()),
        "no pop-up on {} (count {}): {:?}\n{}",
        monitor.name,
        count(),
        common::layers(),
        shell.log_text()
    );
    sleep(Duration::from_millis(800));
    // A pop-up shows its actions without expanding: the outlined button below the texts. Its left end is a half
    // circle of outlineVariant: down a column 8 dp into the button, the first outline pixel below the icon circle is
    // its top, the next run its bottom.
    let card = Card::of(&monitor);
    let shot = common::screenshot(&monitor.name);
    let outline = baseline_dark("outlineVariant");
    let column = card.x + card.dp(16.0) + card.dp(8.0);
    let mut hits = Vec::new();
    let mut y = card.y + card.dp(58.0);
    let bottom = card.y + card.dp(200.0);
    let mut inside = false;
    while y < bottom {
        let near = distance(pixel(&shot, &monitor, column, y), outline) <= 24;
        if near && !inside {
            hits.push(y);
        }
        inside = near;
        y += 1.0 / monitor.scale;
    }
    assert!(
        hits.len() >= 2,
        "the action button's outline at x {column}: {hits:?}"
    );
    let middle = (hits[0] + hits[1]) / 2.0;
    hover_and_click(&monitor, (card.x + card.dp(16.0) + card.dp(20.0), middle));
    let deadline = Instant::now() + Duration::from_secs(5);
    while sender.try_wait().expect("notify-send's state").is_none() {
        assert!(
            Instant::now() < deadline,
            "the action was not invoked:\n{}",
            shell.log_text()
        );
        sleep(Duration::from_millis(50));
    }
    let mut said = String::new();
    sender
        .stdout
        .take()
        .expect("notify-send's output")
        .read_to_string(&mut said)
        .expect("notify-send's output");
    assert_eq!(said.trim(), "reply");
    // The action ended the pop-up.
    assert!(wait_for(Duration::from_secs(2), || pop_ups(&monitor.name).is_empty()));
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn icons_pictures_replacement_and_urgency() {
    let shell = start("Notifications");
    let monitor = focused();
    let icon = fixture("icons/rig-app.png");
    let wide = fixture("wide.png");
    let image_hint = format!("string:image-path:{wide}");
    let id = notify_send(&[
        "-p",
        "-a",
        "RigApp",
        "-n",
        &icon,
        "-h",
        &image_hint,
        "Photo",
        "From the trip",
    ]);
    let id = id.trim().to_owned();
    assert!(wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
        .is_empty()));
    sleep(Duration::from_millis(800));
    let card = Card::of(&monitor);
    let shot = common::screenshot(&monitor.name);
    // The app's icon, 24 dp in the 40 dp circle at (16, 14) dp.
    let icon_pixel = pixel(
        &shot,
        &monitor,
        card.x + card.dp(36.0),
        card.y + card.dp(34.0),
    );
    assert!(
        distance(icon_pixel, [0x33, 0x66, 0x99]) <= 8,
        "the app's icon: {icon_pixel:?}"
    );
    // The picture, 48 dp at the end of the texts' row (y 32 dp), its corners rounded 12 dp.
    let picture = pixel(
        &shot,
        &monitor,
        card.x + card.width - card.dp(16.0) - card.dp(24.0),
        card.y + card.dp(32.0) + card.dp(24.0),
    );
    assert!(
        distance(picture, [0xcc, 0x44, 0x22]) <= 8,
        "the picture: {picture:?}"
    );
    assert_eq!(count(), 1);
    // Sent again under its id: the same notification, still one.
    notify_send(&["-r", &id, "-a", "RigApp", "Photo", "Two photos"]);
    sleep(Duration::from_millis(500));
    assert_eq!(count(), 1);
    // A notification of low urgency never pops up (it is kept, in the silent section).
    common::ipc(&["notifications", "clear"]);
    assert!(wait_for(Duration::from_secs(3), || count() == 0));
    assert!(wait_for(Duration::from_secs(3), || pop_ups(&monitor.name).is_empty()));
    notify_send(&["-u", "low", "-a", "RigApp", "Quiet", "Nothing urgent"]);
    assert!(wait_for(Duration::from_secs(3), || count() == 1));
    assert!(
        !wait_for(Duration::from_millis(1500), || !pop_ups(&monitor.name)
            .is_empty()),
        "a low urgency pop-up"
    );
    // A transient one pops up but is not kept.
    notify_send(&["-e", "-a", "RigApp", "Volume", "50%"]);
    assert!(wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
        .is_empty()));
    assert_eq!(count(), 1);
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn do_not_disturb_and_the_shade_keep_the_pop_ups_away() {
    let shell = start("Notifications,Shade");
    let monitor = focused();
    assert_eq!(
        common::ipc(&["notifications", "dnd"]),
        (0, "false\n".to_owned())
    );
    assert_eq!(common::ipc(&["notifications", "toggleDnd"]).0, 0);
    assert_eq!(
        common::ipc(&["notifications", "dnd"]),
        (0, "true\n".to_owned())
    );
    notify_send(&["-a", "RigApp", "Quiet please", "Body"]);
    assert!(wait_for(Duration::from_secs(3), || count() == 1));
    assert!(
        !wait_for(Duration::from_millis(1500), || !pop_ups(&monitor.name)
            .is_empty()),
        "a pop-up with do not disturb"
    );
    assert_eq!(common::ipc(&["notifications", "toggleDnd"]).0, 0);
    // A pop-up, then the shade opens on its output: the pop-up goes, the notification stays (the shade lists it).
    notify_send(&["-u", "critical", "-a", "RigApp", "Shown", "Body"]);
    assert!(wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
        .is_empty()));
    let (code, said) = common::ipc(&["shade", "openOn", &monitor.name, "notifications"]);
    assert_eq!(code, 0, "ipc shade openOn: {said}\n{}", shell.log_text());
    assert!(
        wait_for(Duration::from_secs(3), || pop_ups(&monitor.name).is_empty()),
        "the pop-up stayed under the shade"
    );
    assert_eq!(count(), 2);
    // While the shade is open there, nothing pops up there.
    notify_send(&["-a", "RigApp", "Under the shade", "Body"]);
    assert!(wait_for(Duration::from_secs(3), || count() == 3));
    assert!(!wait_for(Duration::from_millis(1500), || !pop_ups(
        &monitor.name
    )
    .is_empty()));
    common::ipc(&["shade", "close"]);
    // `clear` dismisses them all.
    assert_eq!(common::ipc(&["notifications", "clear"]).0, 0);
    assert!(wait_for(Duration::from_secs(3), || count() == 0));
    drop(shell);
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_pop_up_waits_while_the_pointer_rests_on_it() {
    let shell = start("Notifications");
    let monitor = focused();
    let sent = Instant::now();
    notify_send(&["-a", "RigApp", "Held", "The pointer rests on it"]);
    assert!(
        wait_for(Duration::from_secs(5), || !pop_ups(&monitor.name)
            .is_empty()),
        "no pop-up on {}:\n{}",
        monitor.name,
        shell.log_text()
    );
    // The pointer comes to the card's middle once it has slid in, rests there for 7 s (past the 5 s timeout), then
    // goes to the output's lower left corner, off the card (the window's input region is the card alone).
    let card = Card::of(&monitor);
    let (width, height) = monitor.logical();
    let middle = (card.x + card.width / 2.0, card.y + card.dp(36.0));
    let mut pointer = crate::common::rig_command(pointer_program())
        .args(["--output", &monitor.name, "--extent"])
        .args([width.round().to_string(), height.round().to_string()])
        .args([
            "wait",
            "500",
            "move",
            &middle.0.round().to_string(),
            &middle.1.round().to_string(),
        ])
        .args([
            "wait",
            "7000",
            "move",
            "4",
            &(height - 4.0).round().to_string(),
        ])
        .args(["wait", "500"])
        .env_clear()
        .envs(crate::common::passed_env().into_iter().filter(|(name, _)| {
            name == "WAYLAND_DISPLAY" || name == "XDG_RUNTIME_DIR" || name == "PATH"
        }))
        .stdin(Stdio::null())
        .spawn()
        .expect("hypertk-pointer");
    // Past its 5 s the pop-up is still up: the pointer holds it (Notifications.setHovered).
    sleep(Duration::from_millis(7000).saturating_sub(sent.elapsed()));
    assert_eq!(
        pop_ups(&monitor.name).len(),
        1,
        "the pop-up went while the pointer rested on it:\n{}",
        shell.log_text()
    );
    let status = pointer.wait().expect("hypertk-pointer ends");
    assert!(status.success(), "hypertk-pointer: {status}");
    let left = Instant::now();
    // Let go, the timeout starts over: 5 s from the pointer leaving, then 160 ms to slide out.
    sleep(Duration::from_millis(3000));
    assert_eq!(
        pop_ups(&monitor.name).len(),
        1,
        "the timeout did not start over when the pointer left"
    );
    assert!(
        wait_for(Duration::from_secs(5), || pop_ups(&monitor.name).is_empty()),
        "the pop-up stayed {:?} after the pointer left",
        left.elapsed()
    );
    assert!(left.elapsed() >= Duration::from_millis(3000));
    assert_eq!(count(), 1, "the notification stays in the store");
    drop(shell);
}
