// hyper-shell, no QML counterpart: the lock in the rig (docs/SHELL-P4.md, "Tests", p4-lock): the shell with
// `HYPER_SHELL_MODULES=Lock`, HyperTK's fake libpam and a script of the shell's PAM service, locked by IPC and by
// logind's `Lock` from a fake logind on the shell's system bus, unlocked by a password typed with `hypertk-keyboard`
// (wrong, then right) or tapped on the lock screen's own on-screen keyboard. Expected values come from Lock.qml and the
// protocols (`hyperctl -j locked`, the fake's transcript), never from the code under test.
//
// Run: cargo test --offline -p hyper-shell --test rig_lock -- --ignored --test-threads=1, with HYPERTK_RIG_HYPERCTL
// set (every shell start is a rig of its own, tests/common); the helper programs as `HYPERTK_KEYBOARD` and
// `HYPERTK_POINTER`.
//
// Owner: p4-lock (docs/SHELL-P4.md).

mod common;
mod p4_lock_support;

use std::time::Duration;

use p4_lock_support::{
    FakeLogind, RIGHT, SESSION_ID, WRONG, changed_fraction, click, contrast, fake_libpam, keyboard,
    marker_path, monitors, pam_script, session_locked, wait_for, wait_for_line,
};

/// The rig's default outputs: a 6.5-inch phone and a 13.3-inch laptop (docs/SHELL-P4.md, "Tests").
const DISPLAYS: &str = r#"{"HTK-1":{"diagonal":6.5},"HTK-2":{"diagonal":13.3}}"#;
const TABLET_INPUT: &str = r#"{"touch":true,"pointer":false,"keyboard":true,"tabletMode":true}"#;

/// The answers of the fake's transcript (docs/api/hypertk-svc-pam.md section 5).
const MATCH: &str = "answer 0 match";
const MISMATCH: &str = "answer 0 mismatch";

/// The shell with the lock, the fake libpam and a script expecting `password`; the transcript's path.
fn start(
    name: &str,
    password: &str,
    extra: &[(&str, &str)],
) -> (common::RunningShell, std::path::PathBuf) {
    // A fresh rig per start never begins locked; the shell's restart lock needs HyperWM to let a new lock client take
    // over a lock whose client died, so the key is in the database before HyperWM starts.
    let dir = common::test_dir(name);
    let pam_dir = dir.join("pam");
    let transcript = pam_script(&pam_dir, password);
    let libpam = fake_libpam();
    let (libpam, pam_dir) = (libpam.display().to_string(), pam_dir.display().to_string());
    let mut env = vec![
        ("HYPER_SHELL_MODULES", "Lock"),
        ("HYPER_SHELL_DEV", "1"),
        ("HYPER_SHELL_DISPLAYS", DISPLAYS),
        ("HYPER_SHELL_LIBPAM", libpam.as_str()),
        ("HYPER_SHELL_PAM_DIR", pam_dir.as_str()),
    ];
    env.extend_from_slice(extra);
    let shell = common::start_shell_with(common::ShellStart {
        dir: Some(dir),
        env: env
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
        hyperwm: "hyperwm.config{ misc = { allow_session_lock_restore = true } }\n".to_owned(),
        ..common::ShellStart::default()
    });
    (shell, transcript)
}

/// Core/js/baseline.js's `error` role, `[dark, light]`: Material Color Utilities' error palette (hue 25, chroma 84) at
/// tones 80 and 40, the same for every source colour and scheme type, so the rig's wallpaper does not change it.
const ERROR_ROLE: [[u8; 3]; 2] = [[0xff, 0xb4, 0xab], [0xba, 0x1a, 0x1a]];
/// How far a channel may be from the role and still count (anti-aliasing leaves the glyphs' and the border's cores at
/// the colour itself).
const ERROR_TOLERANCE: u8 = 10;
/// Fewest pixels in the error colour that "Wrong password" (22 dp, medium) and the focused field's 2 dp border make on
/// either of the rig's outputs.
const ERROR_PIXELS: usize = 200;

/// Theme.error for the shell's `dark_mode` (its built-in default, true, while the test's files set no value).
fn error_colour(shell: &common::RunningShell) -> [u8; 3] {
    let dark = common::shell_setting_or_default(&shell.dir, "dark_mode")
        .as_bool()
        .unwrap_or(true);
    ERROR_ROLE[usize::from(!dark)]
}

/// The pixels of a screenshot within [`ERROR_TOLERANCE`] of `colour` in every channel.
fn colour_count(shot: &(u32, u32, Vec<u8>), colour: [u8; 3]) -> usize {
    shot.2
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| {
            pixel
                .iter()
                .zip(colour)
                .all(|(channel, want)| channel.abs_diff(want) <= ERROR_TOLERANCE)
        })
        .count()
}

/// `hyper-shell ipc lock isLocked`.
fn is_locked() -> bool {
    common::ipc(&["lock", "isLocked"]).1.trim() == "true"
}

/// Waits until both the shell and HyperWM say the session is locked.
fn wait_locked(shell: &common::RunningShell) {
    assert!(
        wait_for(Duration::from_secs(10), || session_locked() && is_locked()),
        "the session did not lock:\n{}",
        shell.log_text()
    );
}

/// Waits until both say it is unlocked (Lock.qml's 300 ms unlock, bounded by 2 s).
fn wait_unlocked(shell: &common::RunningShell) {
    assert!(
        wait_for(Duration::from_secs(2), || !is_locked() && !session_locked()),
        "the session did not unlock:\n{}",
        shell.log_text()
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn a_typed_password_unlocks_the_lock_on_every_output() {
    let (shell, transcript) = start("lock-typed", RIGHT, &[]);
    let outputs = monitors();
    assert_eq!(outputs.len(), 2, "the rig's two outputs");
    let before: Vec<_> = outputs
        .iter()
        .map(|monitor| common::screenshot(&monitor.name))
        .collect();
    assert!(!is_locked());
    // `shell lock` (ShellState.lockRequested).
    assert_eq!(common::ipc(&["shell", "lock"]).0, 0);
    wait_locked(&shell);
    // The lock is the compositor's (HyperWM's lock state, `wait_locked`/`wait_unlocked`): the shell writes no marker.
    assert!(
        !marker_path().exists(),
        "no lock marker in the rig's runtime directory"
    );
    // Every output shows a lock surface; the active one (the focused monitor) the lock screen with the lock icon and
    // the hint at the bottom, the other one a clock in the middle.
    std::thread::sleep(Duration::from_millis(1500));
    let focused = common::monitors()
        .into_iter()
        .find(|monitor| monitor.get("focused").and_then(serde_json::Value::as_bool) == Some(true))
        .and_then(|monitor| {
            monitor
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .expect("a focused monitor");
    for (monitor, before) in outputs.iter().zip(&before) {
        let after = common::screenshot(&monitor.name);
        let changed = changed_fraction(before, &after);
        assert!(
            changed > 0.5,
            "{}: only {changed} of the pixels changed",
            monitor.name
        );
        let bottom = contrast(&after, (0.3, 0.7), (0.85, 1.0));
        if monitor.name == focused {
            assert!(
                bottom > 60.0,
                "{}: no lock icon or hint at the bottom ({bottom})",
                monitor.name
            );
        } else {
            assert!(
                bottom < 40.0,
                "{}: something at the bottom of another screen ({bottom})",
                monitor.name
            );
            let middle = contrast(&after, (0.2, 0.8), (0.3, 0.7));
            assert!(
                middle > 60.0,
                "{}: no clock in the middle ({middle})",
                monitor.name
            );
        }
    }
    // A wrong password: typing opens the bouncer (no error colour yet), Return submits it, PAM says no, the session
    // stays locked and the bouncer shows Theme.error (AuthController.messageIsError: Bouncer.qml's message, the
    // field's border in PasswordField.qml).
    let error = error_colour(&shell);
    keyboard(&["type", WRONG, "wait", "300"]);
    std::thread::sleep(Duration::from_millis(500));
    let typed = colour_count(&common::screenshot(&focused), error);
    assert!(
        typed < ERROR_PIXELS / 4,
        "{focused}: {typed} pixels in the error colour before the submit"
    );
    keyboard(&["key", "Return"]);
    assert!(
        wait_for_line(&transcript, MISMATCH, 1, Duration::from_secs(5)),
        "no mismatch in {:?}\n{}",
        p4_lock_support::transcript(&transcript),
        shell.log_text()
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(is_locked());
    assert!(session_locked());
    let rejected = colour_count(&common::screenshot(&focused), error);
    assert!(
        rejected >= ERROR_PIXELS && rejected >= typed + ERROR_PIXELS,
        "{focused}: the bouncer does not show the error colour ({rejected} pixels after the wrong password, {typed} \
         before)"
    );
    let lines = p4_lock_support::transcript(&transcript);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("start service=hyper-shell")
                && line.ends_with("confdir=yes")),
        "{lines:?}"
    );
    // The right one unlocks.
    keyboard(&["type", RIGHT, "wait", "200", "key", "Return"]);
    assert!(
        wait_for_line(&transcript, MATCH, 1, Duration::from_secs(5)),
        "no match in {:?}\n{}",
        p4_lock_support::transcript(&transcript),
        shell.log_text()
    );
    wait_unlocked(&shell);
    // The lock is the compositor's (HyperWM's lock state, `wait_locked`/`wait_unlocked`): the shell writes no marker.
    assert!(
        !marker_path().exists(),
        "no lock marker in the rig's runtime directory"
    );
    // Nothing of the passwords in the shell's log.
    let log = shell.log_text();
    assert!(!log.contains(RIGHT) && !log.contains(WRONG), "{log}");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_lock_screens_keyboard_taps_the_password_in_tablet_mode() {
    let (shell, transcript) = start("lock-tablet", RIGHT, &[("HYPER_SHELL_INPUT", TABLET_INPUT)]);
    assert_eq!(common::ipc(&["lock", "lock"]).0, 0);
    wait_locked(&shell);
    std::thread::sleep(Duration::from_millis(800));
    // The phone keyboard on HTK-1, made active by a click there.
    let phone = monitors()
        .into_iter()
        .find(|monitor| monitor.name == "HTK-1")
        .expect("HTK-1");
    click(
        &phone,
        phone.logical_width / 2.0,
        phone.logical_height / 2.0,
    );
    assert_eq!(common::ipc(&["lock", "showBouncer"]).1.trim(), "ok");
    std::thread::sleep(Duration::from_millis(600));
    // LatinIME's keys: the letters, "-" on the symbols page.
    let mut taps: Vec<&str> = Vec::new();
    for c in RIGHT.chars() {
        if c == '-' {
            taps.extend(["symbols", "-", "symbols"]);
        } else {
            taps.push(match c {
                'r' => "r",
                'i' => "i",
                'g' => "g",
                'h' => "h",
                't' => "t",
                'm' => "m",
                'a' => "a",
                'd' => "d",
                'e' => "e",
                'u' => "u",
                'p' => "p",
                other => panic!("no key for {other}"),
            });
        }
    }
    taps.push("enter");
    for id in taps {
        assert_eq!(
            common::ipc(&["lock", "tapKey", id]).1.trim(),
            "ok",
            "tapKey {id}"
        );
        std::thread::sleep(Duration::from_millis(60));
    }
    assert!(
        wait_for_line(&transcript, MATCH, 1, Duration::from_secs(5)),
        "no match in {:?}\n{}",
        p4_lock_support::transcript(&transcript),
        shell.log_text()
    );
    wait_unlocked(&shell);
    // The lock is the compositor's (HyperWM's lock state, `wait_locked`/`wait_unlocked`): the shell writes no marker.
    assert!(
        !marker_path().exists(),
        "no lock marker in the rig's runtime directory"
    );
    // The played taps need HYPER_SHELL_DEV=1 and a bouncer.
    assert_eq!(common::ipc(&["lock", "tapKey", "a"]).1.trim(), "no bouncer");
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn loginds_lock_signal_locks_the_session() {
    let logind = FakeLogind::start();
    let log = logind.log();
    let (shell, transcript) = start("lock-logind", RIGHT, &[("XDG_SESSION_ID", SESSION_ID)]);
    assert!(
        wait_for(Duration::from_secs(10), || log
            .contains(&format!("GetSession({SESSION_ID})"))),
        "the shell did not ask logind for its session: {:?}\n{}",
        log.all(),
        shell.log_text()
    );
    // Not locked: the sleep delay is held, the hint says unlocked.
    assert!(
        wait_for(Duration::from_secs(5), || log
            .contains("SetLockedHint(false)")
            && log
                .all()
                .iter()
                .any(|call| call.starts_with("Inhibit(sleep,hyper-shell,"))),
        "{:?}",
        log.all()
    );
    assert!(!is_locked());
    // `loginctl lock-session`: the session's Lock.
    logind.emit_lock();
    wait_locked(&shell);
    assert!(
        wait_for(Duration::from_secs(5), || log
            .contains("SetLockedHint(true)")),
        "the hint was not published: {:?}",
        log.all()
    );
    // Unlocked by the password; the hint follows.
    std::thread::sleep(Duration::from_millis(800));
    keyboard(&["type", RIGHT, "wait", "200", "key", "Return"]);
    assert!(wait_for_line(&transcript, MATCH, 1, Duration::from_secs(5)));
    wait_unlocked(&shell);
    let hints: Vec<String> = log
        .all()
        .into_iter()
        .filter(|call| call.starts_with("SetLockedHint"))
        .collect();
    assert_eq!(
        hints.last().map(String::as_str),
        Some("SetLockedHint(false)"),
        "{hints:?}"
    );
}
