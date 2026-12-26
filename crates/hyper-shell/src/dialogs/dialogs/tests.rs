// hyper-shell, no QML counterpart: the dialogs' coordinator against the headless agents (docs/SHELL.md, "Agents and
// dialogs"): one dialog per kind, queueing in order, withdrawal while queued, kinds side by side, waiting while
// locked, `state_json` (never a field's text) and the dev IPC target.
//
// Owner: p2-osd-power-tray-dialogs.

use std::rc::Rc;

use hypertk::IpcServer;
use hypertk::core::EventLoop;
use hypertk::core::testing::ShortTempDir;
use hypertk::testing::HeadlessWindow;
use serde_json::Value;

use super::*;
use crate::core::screen_profile::{ScreenInfo, ScreenProfile};
use crate::dialogs::dialogs::test_support::{host, type_text};
use crate::ipc::testing::call;
use crate::services::agents::{
    IdentityKind, PairingKind, PolkitIdentity, PolkitOutcome, PolkitPrompt, SecretField,
    SecretsKind,
};

/// The coordinator drawing its dialogs into a headless window.
fn coordinator(shell: &Shell, window: &HeadlessWindow) -> Rc<Dialogs> {
    let (factory_shell, parent) = (shell.clone(), window.content_item());
    let factory: WindowFactory = Box::new(move |screen| {
        let profile = ScreenProfile::new(
            &factory_shell,
            ScreenInfo::fixed(screen, 1280.0, 720.0, 1.0),
        );
        Ok(DialogWindow::headless(&factory_shell, profile, &parent))
    });
    Dialogs::with_factory(shell, Some(factory))
}

fn polkit_request() -> Rc<PolkitRequest> {
    let request = PolkitRequest::headless(
        "org.example.test",
        "Authentication is needed",
        "",
        vec![PolkitIdentity {
            kind: IdentityKind::UnixUser(1000),
            name: "tester".into(),
            display_name: "Test User".into(),
        }],
    );
    request.prompt.set(Some(PolkitPrompt {
        text: "Password: ".into(),
        echo: false,
    }));
    request
}

fn secrets_request(ssid: &str) -> Rc<SecretsRequest> {
    SecretsRequest::headless(
        ssid,
        ssid,
        SecretsKind::WifiPsk,
        vec![SecretField {
            key: "psk".into(),
            label: "Password".into(),
            secret: true,
            initial: String::new(),
        }],
    )
}

fn parse(state: &str) -> Value {
    serde_json::from_str(state).expect("JSON")
}

#[test]
fn one_dialog_per_kind_and_the_queue() {
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let agents = &host.shell.services.agents;
    assert_eq!(
        dialogs.state_json(),
        r#"{"polkit":null,"secrets":null,"pairing":null}"#
    );
    let first = polkit_request();
    let second = polkit_request();
    agents.polkit_requests.emit(first.clone());
    agents.polkit_requests.emit(second.clone());
    let shown = dialogs.polkit_dialog().expect("a polkit dialog");
    assert!(Rc::ptr_eq(&shown.request, &first));
    let state = parse(&dialogs.state_json());
    assert_eq!(state["polkit"]["queued"], 1);
    assert_eq!(
        state["polkit"]["screen"],
        host.shell.shell_state.focused_screen()
    );
    assert_eq!(state["polkit"]["title"], "Authentication required");
    // The first ends: the second shows.
    first.finish(PolkitOutcome::Authenticated);
    let shown = dialogs.polkit_dialog().expect("the next dialog");
    assert!(Rc::ptr_eq(&shown.request, &second));
    assert_eq!(parse(&dialogs.state_json())["polkit"]["queued"], 0);
    // Cancelled by the user: nothing left.
    shown.cancel();
    assert_eq!(second.recorded(), ["cancel"]);
    assert!(dialogs.polkit_dialog().is_none());
}

#[test]
fn a_withdrawn_request_leaves_the_queue_and_kinds_show_side_by_side() {
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let agents = &host.shell.services.agents;
    let first = secrets_request("One");
    let second = secrets_request("Two");
    let third = secrets_request("Three");
    agents.secrets_requests.emit(first.clone());
    agents.secrets_requests.emit(second.clone());
    agents.secrets_requests.emit(third.clone());
    assert_eq!(parse(&dialogs.state_json())["secrets"]["queued"], 2);
    second.cancelled.emit(());
    assert_eq!(parse(&dialogs.state_json())["secrets"]["queued"], 1);
    // A pairing question shows beside it.
    let pairing = PairingRequest::headless("Mouse", "00:11:22:33:44:55", PairingKind::Authorize);
    agents.pairing_requests.emit(pairing.clone());
    assert!(dialogs.secrets_dialog().is_some());
    assert!(dialogs.pairing_dialog().is_some());
    // The first withdrawn while shown: the third shows (the second is gone).
    first.cancelled.emit(());
    let shown = dialogs.secrets_dialog().expect("the next dialog");
    assert!(Rc::ptr_eq(&shown.request, &third));
    assert_eq!(shown.card.title.get(), "Three");
    assert!(second.recorded().is_empty());
}

#[test]
fn dialogs_wait_while_locked() {
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let agents = &host.shell.services.agents;
    let state = &host.shell.shell_state;
    state.locked.set(true);
    let request = polkit_request();
    agents.polkit_requests.emit(request.clone());
    assert!(dialogs.polkit_dialog().is_none());
    assert_eq!(parse(&dialogs.state_json())["polkit"], Value::Null);
    state.locked.set(false);
    assert!(dialogs.polkit_dialog().is_some());
    // A dialog up when the lock comes stays.
    state.locked.set(true);
    assert!(dialogs.polkit_dialog().is_some());
    let pairing = PairingRequest::headless("Mouse", "00:11:22:33:44:55", PairingKind::Authorize);
    agents.pairing_requests.emit(pairing);
    assert!(dialogs.pairing_dialog().is_none());
    state.locked.set(false);
    assert!(dialogs.pairing_dialog().is_some());
}

#[test]
fn the_state_never_has_a_fields_text() {
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let agents = &host.shell.services.agents;
    agents.secrets_requests.emit(secrets_request("Cafe"));
    host.frame(1000);
    host.frame(1300);
    type_text(&host.window, "made-up-psk-in-state", 1400);
    host.frame(1600);
    let text = dialogs.state_json();
    assert!(!text.contains("made-up-psk-in-state"), "{text}");
    assert!(
        text.starts_with(r#"{"polkit":null,"secrets":{"screen":"#),
        "{text}"
    );
    assert!(text.ends_with(r#","pairing":null}"#), "{text}");
    let state = parse(&text);
    let secrets = &state["secrets"];
    assert_eq!(
        secrets["fields"],
        serde_json::json!([{"key": "psk", "filled": true, "secret": true}])
    );
    let buttons = secrets["buttons"].as_array().expect("buttons");
    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0]["label"], "Cancel");
    assert_eq!(buttons[1]["label"], "Connect");
    assert_eq!(buttons[1]["enabled"], true);
    // The rectangles are where the buttons are drawn.
    let rects = dialogs.secrets_dialog().unwrap().card.button_rects();
    assert_eq!(buttons[1]["x"].as_f64().unwrap(), rects[1].x);
    assert_eq!(buttons[1]["width"].as_f64().unwrap(), rects[1].width);
    assert_eq!(
        buttons[1]["height"].as_f64().unwrap(),
        host.profile.dp(40.0)
    );
    // Members in the documented order.
    let keys = text.find(r#""screen""#).unwrap() < text.find(r#""title""#).unwrap()
        && text.find(r#""title""#).unwrap() < text.find(r#""fields""#).unwrap()
        && text.find(r#""fields""#).unwrap() < text.find(r#""buttons""#).unwrap()
        && text.find(r#""buttons""#).unwrap() < text.find(r#""queued""#).unwrap();
    assert!(keys, "{text}");
}

#[test]
fn the_dev_ipc_target() {
    let event_loop = EventLoop::new().unwrap();
    let dir = ShortTempDir::new("hsdlg").unwrap();
    let server = IpcServer::bind_at(&dir.path().join("ipc.sock")).unwrap();
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let _handler = dialogs.register_ipc(&server);
    let path = server.path();
    assert_eq!(
        call(&event_loop, &path, "dialogs", "state", &[]),
        Ok(IpcValue::String(
            r#"{"polkit":null,"secrets":null,"pairing":null}"#.into()
        ))
    );
    // Without HYPER_SHELL_DEV no target (and a headless context has no server).
    let plain = Dialogs::new(&host.shell);
    assert!(plain.ipc.borrow().is_none());
}

#[test]
fn close_cancels_what_shows_and_what_waits() {
    let host = host();
    let dialogs = coordinator(&host.shell, &host.window);
    let agents = &host.shell.services.agents;
    let shown = secrets_request("One");
    let waiting = secrets_request("Two");
    agents.secrets_requests.emit(shown.clone());
    agents.secrets_requests.emit(waiting.clone());
    let pairing = PairingRequest::headless("Mouse", "00:11:22:33:44:55", PairingKind::Authorize);
    agents.pairing_requests.emit(pairing.clone());
    let window = dialogs.secrets_dialog().unwrap().window.clone();
    dialogs.close();
    assert_eq!(shown.recorded(), ["cancel"]);
    assert_eq!(waiting.recorded(), ["cancel"]);
    assert_eq!(pairing.recorded(), ["reject"]);
    assert!(window.is_closed());
    // Requests after the close are not taken.
    agents.secrets_requests.emit(secrets_request("Three"));
    assert!(dialogs.secrets_dialog().is_none());
}
