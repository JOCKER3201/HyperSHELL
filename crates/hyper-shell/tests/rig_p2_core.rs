// hyper-shell, no QML counterpart: p2-core's rig tests (docs/SHELL.md section 34): the shell with every module of this
// build (P1 to P5) starts in the rig, logs that none of its three agents could register (the rig's buses have no
// polkit, NetworkManager or BlueZ: section 30's texts) and keeps running; `hyper-shell ipc show` lists the targets in
// module order with section 28's signatures; the Audio adapter of the running shell follows a private PipeWire
// (tests/p2_core_support/pipewire.rs) when the shell is given its `PIPEWIRE_REMOTE`.
//
// Owner: p2-core.

mod common;
mod p2_core_support;

use std::thread::sleep;
use std::time::{Duration, Instant};

/// A mouse and a keyboard, no touchscreen: the profile does not depend on the rig's virtual devices.
const INPUT: &str = r#"{"touch": false, "pointer": true, "keyboard": true, "tabletMode": false}"#;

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

/// `ipc show`'s targets with their function lines, in order.
fn targets() -> Vec<(String, Vec<String>)> {
    let (code, text) = common::ipc(&["show"]);
    assert_eq!(code, 0, "ipc show: {text}");
    let mut targets: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("target ") {
            targets.push((name.to_owned(), Vec::new()));
        } else if let Some(function) = line.strip_prefix("  function ")
            && let Some((_, functions)) = targets.last_mut()
        {
            functions.push(function.to_owned());
        }
    }
    targets
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shell_starts_with_every_module_and_goes_on_without_its_agents() {
    let mut shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(60));
    // docs/SHELL.md section 30: one warning per agent, the shell goes on.
    let lines = [
        "agents: polkit agent is not registered: ",
        "agents: NetworkManager agent is not registered: ",
        "agents: BlueZ agent is not registered: ",
    ];
    let logged = wait_for(Duration::from_secs(20), || {
        let log = shell.log_text();
        lines.iter().all(|line| log.contains(line))
    });
    assert!(
        logged,
        "the agents' lines are missing:\n{}",
        shell.log_text()
    );
    sleep(Duration::from_secs(2));
    assert!(
        shell.rig.wait_compositor(Duration::ZERO).unwrap().is_none(),
        "the shell keeps running:\n{}",
        shell.log_text()
    );
    assert_eq!(
        common::ipc(&["shell", "version"]),
        (0, "0.0.1\n".to_owned())
    );
    let log = shell.log_text();
    assert!(!log.contains("panicked"), "{log}");
    // Every module of the default list is loaded: the QML's (P1 to P4, Lock and Keyboard included since P4) and the
    // Rust shell's own (Idle, Screensaver; docs/SHELL-P5.md section 13, R4; Settings, docs/SETTINGS.md section 3.3).
    // Regression (integration-shell): this test still expected Lock and Keyboard to be missing after P4 had made them
    // modules.
    for module in [
        "Wallpaper",
        "Notifications",
        "Shade",
        "Osd",
        "PowerMenu",
        "AppDrawer",
        "Home",
        "Lock",
        "Keyboard",
        "Idle",
        "Screensaver",
        "Settings",
    ] {
        assert!(
            !log.contains(&format!("no module {module}")),
            "no module {module}:\n{log}"
        );
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn ipc_show_lists_every_target_in_module_order() {
    let _shell = common::start_shell(&[("HYPER_SHELL_INPUT", INPUT)], Duration::from_secs(60));
    let targets = targets();
    let names: Vec<&str> = targets.iter().map(|(name, _)| name.as_str()).collect();
    // `shell` and `frame` (P1), then the modules' targets in the default module order (docs/SHELL.md section 28;
    // docs/SHELL-P3.md section 5: P3's targets where their modules stand; docs/SHELL-P4.md section 5 and
    // docs/SHELL-P5.md section 11: `lock`, `keyboard`, `idle`, `screensaver`; docs/SETTINGS.md section 12.1:
    // `settings`); PowerMenu has none; `dialogs` only with HYPER_SHELL_DEV=1; last the embedded shell's `debug` target,
    // always registered after the modules (embedded/start.rs; only its `panic` needs HYPER_SHELL_TEST_PANIC=1). The
    // overview and the navigation are HyperWM's: no `recents` or `navigation` target.
    assert_eq!(
        names,
        [
            "shell",
            "frame",
            "notifications",
            "shade",
            "appdrawer",
            "home",
            "osd",
            "lock",
            "keyboard",
            "idle",
            "screensaver",
            "settings",
            "debug"
        ]
    );
    let functions = |target: &str| -> Vec<String> {
        targets
            .iter()
            .find(|(name, _)| name == target)
            .map(|(_, functions)| functions.clone())
            .unwrap_or_default()
    };
    // The settings target opens, raises, toggles and closes HyperDE's settings application (docs/SETTINGS.md section
    // 12.1); the pages, the search and the layout report are the application's own IPC.
    let mut settings: Vec<String> = functions("settings")
        .iter()
        .map(|line| line.split('(').next().unwrap_or_default().to_owned())
        .collect();
    settings.sort();
    assert_eq!(settings, ["close", "open", "openWithToken", "toggle"]);
    for (target, expected) in [
        (
            "notifications",
            &[
                "clear(): void",
                "count(): int",
                "dnd(): bool",
                "toggleDnd(): void",
            ][..],
        ),
        (
            "shade",
            &[
                "open(panel: string): void",
                "openOn(screen: string, panel: string): void",
                "toggle(panel: string): void",
                "details(tile: string): void",
                "close(): void",
                "layout(): string",
                "qsLayout(): string",
                "qsTiles(): string",
                "page(n: int): string",
                "pages(): string",
                "edit(mode: string): string",
                "qsState(): string",
                "status(): string",
                "swipePages(dx: real, ms: int): string",
                "editTap(x: real, y: real): string",
                "dragEnd(speed: real): string",
            ][..],
        ),
        (
            "osd",
            &[
                "volumeUp(): void",
                "volumeDown(): void",
                "mute(): void",
                "brightnessUp(): void",
                "brightnessDown(): void",
            ][..],
        ),
    ] {
        let listed = functions(target);
        for function in expected {
            assert!(
                listed.iter().any(|line| line == function),
                "{target}: {function} missing in {listed:?}"
            );
        }
    }
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_dialogs_target_is_there_in_dev_mode() {
    let _shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("HYPER_SHELL_DEV", "1")],
        Duration::from_secs(60),
    );
    let targets = targets();
    let names: Vec<&str> = targets.iter().map(|(name, _)| name.as_str()).collect();
    // The dev target after the modules', then the always-registered `debug` target.
    assert_eq!(
        names[names.len().saturating_sub(2)..],
        ["dialogs", "debug"],
        "{names:?}"
    );
    // Nothing asked: every kind is null (docs/SHELL.md section 30).
    assert_eq!(
        common::ipc(&["dialogs", "state"]),
        (
            0,
            "{\"polkit\":null,\"secrets\":null,\"pairing\":null}\n".to_owned()
        )
    );
}

#[test]
#[ignore = "needs the rig programs: cargo test --offline -p hyper-shell -- --ignored --test-threads=1 with HYPERTK_RIG_HYPERCTL set"]
fn the_shells_audio_follows_a_private_pipewire() {
    let dir = common::test_dir("p2-core-pipewire");
    let Some(daemon) = p2_core_support::pipewire::Daemon::start(&dir.join("pw")) else {
        return;
    };
    daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
    let remote = daemon.socket().display().to_string();
    let shell = common::start_shell(
        &[("HYPER_SHELL_INPUT", INPUT), ("PIPEWIRE_REMOTE", &remote)],
        Duration::from_secs(60),
    );
    // Osd.qml's `mute()` toggles the default sink's mute through the shell's Audio adapter; pw-dump reads it back.
    let muted = |daemon: &p2_core_support::pipewire::Daemon| {
        daemon
            .props("test-sink")
            .and_then(|props| props.get("mute").and_then(serde_json::Value::as_bool))
    };
    assert_eq!(muted(&daemon), Some(false));
    let toggled = wait_for(Duration::from_secs(20), || {
        common::ipc(&["osd", "mute"]);
        wait_for(Duration::from_secs(2), || muted(&daemon) == Some(true))
    });
    assert!(toggled, "the sink was not muted:\n{}", shell.log_text());
}
