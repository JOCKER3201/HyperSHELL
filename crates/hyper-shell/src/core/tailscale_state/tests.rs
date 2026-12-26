// hyper-shell, no QML counterpart: the tests of TailscaleState with a fixture `tailscale`: the status JSON of
// hyper-shell-logic's `tailscale_status` tests, a login that prints its page twice (opened once), a missing program.

use std::cell::RefCell;
use std::time::Duration;

use super::*;
use crate::core::nm_connections::test_support::{
    event_loop, fixture_program, program_log, run_until, test_dir,
};

/// The P0 tests' `tailscale status --json` (a running device with two peers, one of them online).
const STATUS: &str = r#"{"Version": "1.104.4", "BackendState": "Running", "Self": {"ID": "n1", "HostName": "laptop", "DNSName": "laptop.example.ts.net.", "TailscaleIPs": ["100.64.0.1"], "OS": "linux", "Online": true, "LastSeen": "0001-01-01T00:00:00Z"}, "CurrentTailnet": {"Name": "example.org"}, "Peer": {"nodekey:b": {"ID": "n3", "HostName": "server", "TailscaleIPs": ["100.64.0.3"], "OS": "linux", "Online": false, "LastSeen": "2026-12-20T10:00:00Z"}, "nodekey:a": {"ID": "n2", "HostName": "phone", "TailscaleIPs": ["100.64.0.2"], "OS": "android", "Online": true, "LastSeen": "0001-01-01T00:00:00Z"}}}"#;

/// The URLs opened, and the opener that records them.
type Opened = (Rc<RefCell<Vec<String>>>, Rc<dyn Fn(&str)>);

fn opened() -> Opened {
    let urls: Rc<RefCell<Vec<String>>> = Rc::default();
    let sink = urls.clone();
    (
        urls,
        Rc::new(move |url: &str| sink.borrow_mut().push(url.to_owned())),
    )
}

#[test]
fn the_status_is_read_and_a_login_page_is_opened_once() {
    let event_loop = event_loop();
    let dir = test_dir("tailscale");
    std::fs::write(
        dir.join("status.json"),
        STATUS.replace("Running", "NeedsLogin"),
    )
    .unwrap();
    let program = fixture_program(
        &dir,
        "tailscale",
        r#"case "$1" in
status) cat "$DIR/status.json" ;;
login) printf 'To authenticate, visit:\n\n\thttps://login.example.com/a/1234\n' >&2; printf 'Visit https://login.example.com/a/1234.\n'; cp "$DIR/running.json" "$DIR/status.json" ;;
up) exit 0 ;;
down) echo "down failed: not the operator" >&2; exit 1 ;;
esac"#,
    );
    std::fs::write(dir.join("running.json"), STATUS).unwrap();
    let (urls, opener) = opened();
    let tailscale = TailscaleState::with(Some(program), opener);
    run_until(&event_loop, Duration::from_secs(10), "the status", || {
        tailscale.available.get()
    });
    assert!(tailscale.needs_login.get());
    assert!(!tailscale.connected.get());
    // The tile logs in while a login is needed.
    tailscale.toggle();
    assert_eq!(tailscale.action.get(), "login");
    assert!(tailscale.busy.get());
    run_until(&event_loop, Duration::from_secs(10), "the login", || {
        !tailscale.busy.get()
    });
    assert_eq!(
        *urls.borrow(),
        ["https://login.example.com/a/1234"],
        "heard twice, opened once"
    );
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the new status",
        || tailscale.connected.get(),
    );
    // Connected: the page is forgotten; online count as DMS counts (this device too).
    assert_eq!(tailscale.auth_url.get(), "");
    assert_eq!(tailscale.online_count.get(), 2);
    assert_eq!(tailscale.state.get().tailnet_name, "example.org");
    // A failing action keeps what it said last.
    tailscale.toggle();
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || !tailscale.busy.get(),
    );
    assert_eq!(tailscale.last_error.get(), "down failed: not the operator");
    let log = program_log(&dir, "tailscale");
    assert!(log.contains(&"status --json".to_owned()));
    assert!(log.contains(&"login --timeout=300s".to_owned()));
    assert!(log.contains(&"down".to_owned()));
}

#[test]
fn a_missing_program_is_not_read_again() {
    let event_loop = event_loop();
    let dir = test_dir("tailscale-missing");
    let (_urls, opener) = opened();
    let tailscale = TailscaleState::with(
        Some(dir.join("no-such-tailscale").display().to_string()),
        opener,
    );
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the guard's 127",
        || !tailscale.program_present.get(),
    );
    assert!(!tailscale.available.get());
    tailscale.watched.set(true);
    tailscale.refresh();
    assert!(!tailscale.timer.running.get());
}
