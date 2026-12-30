// hyper-shell, no QML counterpart: rig tests of the agents' dialogs (docs/SHELL.md sections 30 and 34): fake polkit
// Authority, NetworkManager and BlueZ on the shell's private system bus (made before the start); p2-core's fake polkit
// helper (`HYPER_SHELL_POLKIT_HELPER`) and a session id in the shell's environment (the rig has no logind). Each
// request opens `hyper-shell:dialog` over the whole focused output; it is answered with `hypertk-keyboard` and
// `hypertk-pointer` (at the button rectangles the dev IPC's `dialogs state` gives), and each cancel path is taken.
//
// Expected texts and replies come from section 30, the fake helper's protocol (it accepts `right-password`) and the
// interface descriptions the fakes are written from; never from the code under test.
//
// Owner: p2-osd-power-tray-dialogs.

mod common;
mod dialogs_support;

use std::time::Duration;

use dialogs_support::fake_services::{self, Fake};
use dialogs_support::{
    INPUT, click, dialog_state, fake_polkit_helper, focused_monitor, keyboard, layers_of, uid,
    wait_for,
};
use serde_json::Value;

const WRONG: &str = "wrong-password";
const RIGHT: &str = "right-password";

fn start_shell() -> common::RunningShell {
    let helper = fake_polkit_helper();
    common::start_shell(
        &[
            ("HYPER_SHELL_INPUT", INPUT),
            ("HYPER_SHELL_DEV", "1"),
            ("HYPER_SHELL_MODULES", "Osd"),
            (
                "HYPER_SHELL_POLKIT_HELPER",
                helper.to_str().expect("a UTF-8 path"),
            ),
            ("XDG_SESSION_ID", "rig-session"),
            // How far a request got, for a failure's message (no secret is logged at any level).
            (
                "HYPERTK_LOG",
                "info,hyper_shell::services::agents=debug,hyper_shell::dialogs=debug,hypertk_svc_polkit=debug",
            ),
        ],
        Duration::from_secs(30),
    )
}

/// The dialog of a kind in `dialogs state`, `Null` while none shows.
fn dialog_of(kind: &str) -> Value {
    dialog_state()[kind].clone()
}

/// The overlay layer of the dialog covers the focused output.
fn assert_dialog_layer() {
    let monitor = focused_monitor();
    let (width, height) = monitor.logical();
    assert!(
        wait_for(Duration::from_secs(5), || layers_of("hyper-shell:dialog")
            .iter()
            .any(|layer| layer.output == monitor.name
                && layer.level == 3
                && (f64::from(layer.w) - width).abs() <= 1.0
                && (f64::from(layer.h) - height).abs() <= 1.0)),
        "hyper-shell:dialog on {}: {:?}",
        monitor.name,
        layers_of("hyper-shell:dialog")
    );
}

/// Keeps a screenshot of the focused output as `CARGO_TARGET_TMPDIR/rig-dialogs/<name>.png`, for a look at the
/// dialog after a run.
fn keep_screenshot(name: &str) {
    std::thread::sleep(Duration::from_millis(400));
    let (width, height, rgba) = common::screenshot(&focused_monitor().name);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("rig-dialogs");
    std::fs::create_dir_all(&dir).expect("the screenshots' directory");
    let file =
        std::fs::File::create(dir.join(format!("{name}.png"))).expect("the screenshot's file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&rgba))
        .expect("the screenshot written");
}

/// The centre of a button of a shown dialog, by label (window-local logical px = the output's: the window covers it).
fn button_centre(dialog: &Value, label: &str) -> (f64, f64) {
    let button = dialog["buttons"]
        .as_array()
        .and_then(|buttons| buttons.iter().find(|button| button["label"] == label))
        .unwrap_or_else(|| panic!("no button {label}: {dialog}"));
    let number = |name: &str| button[name].as_f64().unwrap_or(0.0);
    (
        number("x") + number("width") / 2.0,
        number("y") + number("height") / 2.0,
    )
}

fn wait_reply(receiver: &std::sync::mpsc::Receiver<fake_services::Reply>) -> fake_services::Reply {
    receiver
        .recv_timeout(Duration::from_secs(15))
        .expect("the agent's reply")
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn polkit_asks_for_the_password() {
    let polkit = fake_services::polkit();
    let shell = start_shell();
    let register = polkit
        .wait_call("Register path=", Duration::from_secs(15))
        .unwrap_or_else(|| panic!("the polkit agent registered:\n{}", shell.log_text()));
    let path = register
        .text
        .trim_start_matches("Register path=")
        .to_owned();
    let agent = register.sender;

    // A wrong password first: the error, the dialog stays; then the right one.
    let reply = fake_services::begin_authentication(&polkit, &agent, &path, "rig-1", uid());
    let asked = std::time::Instant::now();
    // The call is answered by the shell's agent as soon as the dialog is made. Before hypertk-dbus's `Served::new`
    // waited for the object server's dispatch task, about one run in twenty lost this very first call (it reached the
    // connection before the task subscribed to the method calls: no log line, no reply, ever). The long wait stays
    // for a loaded machine; the message says how far the request got.
    let shown = wait_for(Duration::from_secs(30), || !dialog_of("polkit").is_null());
    let log = shell.log_text();
    assert!(
        shown,
        "the polkit dialog after {:?} (agent {agent}; its reply so far: {:?}; the agent offered the request: {}; \
         the dialog was made: {}; dialogs state: {}):\n{log}",
        asked.elapsed(),
        reply
            .try_recv()
            .map(|answer| fake_services::error_name(&answer)),
        log.contains("agents: polkit request"),
        log.contains("dialogs: the polkit dialog shows"),
        dialog_state(),
    );
    eprintln!("the polkit dialog showed after {:?}", asked.elapsed());
    assert_dialog_layer();
    keep_screenshot("polkit");
    let dialog = dialog_of("polkit");
    assert_eq!(dialog["title"], "Authentication required");
    assert_eq!(dialog["screen"], focused_monitor().name);
    assert_eq!(
        dialog["fields"],
        serde_json::json!([{"key": "password", "filled": false, "secret": true}])
    );
    keyboard(&["wait", "300", "type", WRONG, "wait", "200"]);
    assert!(wait_for(
        Duration::from_secs(5),
        || dialog_of("polkit")["fields"][0]["filled"] == true
    ));
    keyboard(&["key", "Return", "wait", "300"]);
    // The helper said no: the field cleared, the dialog up, no reply yet.
    assert!(
        wait_for(Duration::from_secs(10), || {
            let dialog = dialog_of("polkit");
            !dialog.is_null() && dialog["fields"][0]["filled"] == false
        }),
        "the dialog after a wrong password"
    );
    keep_screenshot("polkit-wrong-password");
    std::thread::sleep(Duration::from_millis(500));
    assert!(reply.try_recv().is_err(), "no reply after a wrong password");
    keyboard(&["type", RIGHT, "key", "Return", "wait", "200"]);
    let answer = wait_reply(&reply);
    // The authority gets the reply of its call (the shell's agent runs with hypertk-svc-polkit's default options:
    // no AuthenticationAgentResponse2, the helper reports to polkit itself).
    assert!(
        answer.is_ok(),
        "authenticated: {}",
        fake_services::error_name(&answer)
    );
    assert!(
        polkit
            .calls()
            .iter()
            .all(|call| !call.text.starts_with("Response"))
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("polkit").is_null()));

    // Escape cancels.
    let reply = fake_services::begin_authentication(&polkit, &agent, &path, "rig-2", uid());
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("polkit").is_null()));
    keyboard(&["wait", "300", "key", "Escape", "wait", "200"]);
    let answer = wait_reply(&reply);
    assert_eq!(
        fake_services::error_name(&answer),
        "org.freedesktop.PolicyKit1.Error.Cancelled"
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("polkit").is_null()));

    // The authority cancels: the dialog goes.
    let reply = fake_services::begin_authentication(&polkit, &agent, &path, "rig-3", uid());
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("polkit").is_null()));
    let cancelled = fake_services::cancel_authentication(&polkit, &agent, &path, "rig-3");
    assert!(wait_reply(&cancelled).is_ok());
    assert!(wait_for(Duration::from_secs(5), || dialog_of("polkit").is_null()));
    let _ = wait_reply(&reply);

    // No password in the shell's log.
    let log = shell.log_text();
    assert!(
        !log.contains(WRONG) && !log.contains(RIGHT),
        "a password in the log"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn network_manager_asks_for_a_wifi_password() {
    let nm = fake_services::network_manager();
    let shell = start_shell();
    let register = nm
        .wait_call("Register org.hyperde.shell", Duration::from_secs(15))
        .unwrap_or_else(|| panic!("the secret agent registered:\n{}", shell.log_text()));
    let agent = register.sender;

    let reply = fake_services::get_wifi_secrets(&nm, &agent, "Rig Cafe");
    assert!(
        wait_for(Duration::from_secs(10), || !dialog_of("secrets").is_null()),
        "the secrets dialog:\n{}",
        shell.log_text()
    );
    assert_dialog_layer();
    keep_screenshot("secrets");
    let dialog = dialog_of("secrets");
    assert_eq!(dialog["title"], "Rig Cafe");
    assert_eq!(dialog["fields"][0]["key"], "psk");
    assert_eq!(dialog["fields"][0]["secret"], true);
    keyboard(&[
        "wait",
        "300",
        "type",
        "rig-passphrase-1",
        "key",
        "Return",
        "wait",
        "200",
    ]);
    let answer = wait_reply(&reply).expect("the secrets");
    assert_eq!(
        fake_services::psk_of(&answer).as_deref(),
        Some("rig-passphrase-1")
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("secrets").is_null()));

    // Escape: the user cancelled.
    let reply = fake_services::get_wifi_secrets(&nm, &agent, "Rig Cafe");
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("secrets").is_null()));
    keyboard(&["wait", "300", "key", "Escape", "wait", "200"]);
    assert_eq!(
        fake_services::error_name(&wait_reply(&reply)),
        "org.freedesktop.NetworkManager.SecretAgent.UserCanceled"
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("secrets").is_null()));

    // NetworkManager withdraws the request.
    let reply = fake_services::get_wifi_secrets(&nm, &agent, "Rig Cafe");
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("secrets").is_null()));
    let cancelled = fake_services::cancel_get_secrets(&nm, &agent);
    assert!(wait_reply(&cancelled).is_ok());
    assert!(wait_for(Duration::from_secs(5), || dialog_of("secrets").is_null()));
    let _ = wait_reply(&reply);
    assert!(
        !shell.log_text().contains("rig-passphrase-1"),
        "a passphrase in the log"
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn bluez_asks_to_confirm_a_passkey() {
    let bluez: Fake = fake_services::bluez();
    let shell = start_shell();
    let register = bluez
        .wait_call("RegisterAgent ", Duration::from_secs(15))
        .unwrap_or_else(|| panic!("the BlueZ agent registered:\n{}", shell.log_text()));
    let mut words = register.text.split(' ').skip(1);
    let path = words.next().expect("the agent's path").to_owned();
    assert_eq!(words.next(), Some("KeyboardDisplay"));
    assert!(
        bluez
            .wait_call("RequestDefaultAgent", Duration::from_secs(5))
            .is_some()
    );
    let agent = register.sender;

    let reply = fake_services::request_confirmation(&bluez, &agent, &path, 123456);
    assert!(
        wait_for(Duration::from_secs(10), || !dialog_of("pairing").is_null()),
        "the pairing dialog:\n{}",
        shell.log_text()
    );
    assert_dialog_layer();
    keep_screenshot("pairing");
    // Until the card has grown in, its rectangles are not final.
    std::thread::sleep(Duration::from_millis(400));
    let dialog = dialog_of("pairing");
    assert_eq!(
        dialog["title"],
        format!("Pair with {}?", fake_services::DEVICE_ALIAS)
    );
    let monitor = focused_monitor();
    click(&monitor, button_centre(&dialog, "Pair"));
    let answer = wait_reply(&reply);
    assert!(
        answer.is_ok(),
        "confirmed: {}",
        fake_services::error_name(&answer)
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("pairing").is_null()));

    // "Cancel" rejects.
    let reply = fake_services::request_confirmation(&bluez, &agent, &path, 654321);
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("pairing").is_null()));
    std::thread::sleep(Duration::from_millis(400));
    click(&monitor, button_centre(&dialog_of("pairing"), "Cancel"));
    assert_eq!(
        fake_services::error_name(&wait_reply(&reply)),
        "org.bluez.Error.Rejected"
    );
    assert!(wait_for(Duration::from_secs(5), || dialog_of("pairing").is_null()));

    // BlueZ cancels: the dialog goes.
    let reply = fake_services::request_confirmation(&bluez, &agent, &path, 111111);
    assert!(wait_for(Duration::from_secs(10), || !dialog_of("pairing").is_null()));
    let cancelled = fake_services::cancel_pairing(&bluez, &agent, &path);
    assert!(wait_reply(&cancelled).is_ok());
    assert!(wait_for(Duration::from_secs(5), || dialog_of("pairing").is_null()));
    let _ = wait_reply(&reply);
}
