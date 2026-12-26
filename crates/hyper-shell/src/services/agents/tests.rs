// hyper-shell, no QML counterpart: the tests of the agents: headless requests, and the three agents against HyperTK's
// fakes on private buses standing in for the system bus: polkit's Authority with the fake helper of
// examples/fake_polkit_helper.rs (the helper protocol as hypertk-svc-polkit's contract restates it), NetworkManager's
// AgentManager calling `GetSecrets`/`CancelGetSecrets` (SecretAgent.xml), BlueZ's AgentManager1 calling the Agent1
// methods (doc/org.bluez.Agent.rst). Expected events and replies from those descriptions and docs/SHELL.md section 30.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use hypertk_dbus::zvariant::{ObjectPath, OwnedValue};

use super::*;
use crate::core::nm_connections::test_support::{capture_log, event_loop, log_lines, run_until};
use crate::services::fakes::{bluez, nm, polkit, private_bus};

#[test]
fn a_secret_never_shows_itself() {
    let secret = Secret::new(String::from("hunter2"));
    assert_eq!(format!("{secret:?}"), "Secret(..)");
    assert_eq!(secret.expose(), "hunter2");
    assert!(Secret::default().is_empty());
}

#[test]
fn a_headless_request_starts_without_a_prompt() {
    let request = PolkitRequest::headless(
        "org.example.test",
        "Authentication is needed",
        "",
        Vec::new(),
    );
    assert_eq!(request.prompt.get(), None);
    assert!(!request.busy.get());
    assert!(request.recorded().is_empty());
}

#[test]
fn headless_requests_record_what_the_dialogs_did_without_the_values() {
    let polkit = PolkitRequest::headless(
        "org.example.run",
        "Authentication is needed",
        "",
        Vec::new(),
    );
    // No prompt: an answer is dropped.
    polkit.respond(Secret::copy_from("ignored-secret"));
    polkit.prompt.set(Some(PolkitPrompt {
        text: "Password: ".into(),
        echo: false,
    }));
    polkit.respond(Secret::copy_from("made-up-secret"));
    assert!(polkit.busy.get());
    polkit.select_identity(0);
    polkit.cancel();
    assert_eq!(polkit.recorded(), ["respond", "cancel"]);
    let outcomes: Rc<RefCell<Vec<PolkitOutcome>>> = Rc::default();
    {
        let outcomes = outcomes.clone();
        polkit
            .finished
            .connect(move |outcome| outcomes.borrow_mut().push(*outcome))
            .detach();
    }
    polkit.finish(PolkitOutcome::Cancelled);
    polkit.finish(PolkitOutcome::Authenticated);
    assert_eq!(
        *outcomes.borrow(),
        [PolkitOutcome::Cancelled],
        "finished once"
    );
    let secrets = SecretsRequest::headless("Home", "Home", SecretsKind::WifiPsk, Vec::new());
    secrets.respond(vec![("psk".into(), Secret::copy_from("made-up-secret"))]);
    secrets.cancel();
    assert_eq!(secrets.recorded(), ["respond psk", "cancel"]);
    let pairing =
        PairingRequest::headless("Phone", "AA:BB:CC:DD:EE:02", PairingKind::RequestPinCode);
    pairing.respond_pin(Secret::copy_from("1234"));
    pairing.respond_passkey(123456);
    pairing.accept();
    pairing.reject();
    assert_eq!(pairing.recorded(), ["pin", "passkey", "accept", "reject"]);
}

#[test]
fn labels_names_and_addresses() {
    assert_eq!(secret_label("psk"), "Password");
    assert_eq!(secret_label("identity"), "Identity");
    assert_eq!(secret_label("wep-key2"), "Key");
    assert_eq!(secret_label("private-key"), "Private key");
    assert_eq!(secret_label("otp-token"), "Otp token");
    let passwd = "root:x:0:0:root:/root:/bin/sh\nalice:x:1000:1000:Alice Example,Room 1,,:/home/alice:/bin/sh\nbob:x:1001:1001::/home/bob:/bin/sh\n";
    assert_eq!(gecos_name(passwd, 1000).as_deref(), Some("Alice Example"));
    assert_eq!(gecos_name(passwd, 1001), None);
    assert_eq!(gecos_name(passwd, 4242), None);
    assert_eq!(
        address_of_path("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_02"),
        "AA:BB:CC:DD:EE:02"
    );
    let options = polkit_options(&DevHooks {
        polkit_helper: Some(PathBuf::from("/opt/fake/helper")),
        ..DevHooks::default()
    });
    assert_eq!(options.helper, PathBuf::from("/opt/fake/helper"));
    assert_eq!(options.helper_socket, None);
    assert_eq!(
        polkit_options(&DevHooks::default()),
        PolkitAgentOptions::default()
    );
}

/// The fake helper example (`cargo test` builds every example of the package).
fn fake_helper() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target =
        option_env!("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), |dir| root.join(dir));
    let helper = target.join("debug/examples/fake_polkit_helper");
    assert!(
        helper.is_file(),
        "the fake polkit helper is missing: {} (cargo test builds the examples)",
        helper.display()
    );
    helper
}

/// Registers the agents of a fresh adapter on `bus` with the fake helper and session "c2".
fn agents_on(event_loop: &hypertk::core::EventLoop, system: &Bus) -> Rc<Agents> {
    let agents = Agents::headless();
    let options = PolkitAgentOptions {
        session_id: Some("c2".into()),
        helper: fake_helper(),
        helper_socket: None,
        ..PolkitAgentOptions::default()
    };
    event_loop
        .block_on(Agents::register_on(Rc::downgrade(&agents), system, options))
        .unwrap();
    agents
}

/// The requests of a signal, kept (as the dialogs keep them) while the subscription lives.
fn kept<T: 'static>(signal: &Signal<Rc<T>>) -> (Rc<RefCell<Vec<Rc<T>>>>, hypertk::Subscription) {
    let list: Rc<RefCell<Vec<Rc<T>>>> = Rc::default();
    let sink = list.clone();
    let subscription = signal.connect(move |request| sink.borrow_mut().push(request.clone()));
    (list, subscription)
}

/// Waits for a fake's reply while the loop serves the agent (the reply is sent from this thread's loop).
fn wait_reply<T>(
    event_loop: &hypertk::core::EventLoop,
    receiver: &std::sync::mpsc::Receiver<T>,
) -> T {
    let reply: RefCell<Option<T>> = RefCell::new(None);
    run_until(
        event_loop,
        Duration::from_secs(20),
        "the fake's reply",
        || {
            if reply.borrow().is_none()
                && let Ok(value) = receiver.try_recv()
            {
                *reply.borrow_mut() = Some(value);
            }
            reply.borrow().is_some()
        },
    );
    reply.into_inner().unwrap()
}

fn reply_error(reply: &polkit::Reply) -> Option<String> {
    match reply {
        Ok(_) => None,
        Err(zbus::Error::MethodError(name, _, _)) => Some(name.to_string()),
        Err(other) => Some(other.to_string()),
    }
}

#[test]
fn polkit_requests_run_the_helpers_conversation() {
    let Some(bus) = private_bus("polkit") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let logging = capture_log();
    let authority = polkit::FakePolkit::start(&bus);
    let event_loop = event_loop();
    let system = event_loop.block_on(bus.connect()).unwrap().unwrap();
    let agents = agents_on(&event_loop, &system);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the registration",
        || agents.polkit_registered.get(),
    );
    let registration = authority
        .find_call("RegisterAuthenticationAgent")
        .expect("registered");
    assert!(
        registration.text.contains("session-id"),
        "{}",
        registration.text
    );
    assert!(
        registration
            .text
            .contains("path=/org/freedesktop/PolicyKit1/AuthenticationAgent")
    );
    let me = system.unique_name().unwrap();
    let (requests, _keeping) = kept(&agents.polkit_requests);
    let uid = rustix::process::getuid().as_raw();
    let reply = authority.begin(
        &me,
        hypertk_svc_polkit::DEFAULT_AGENT_PATH,
        polkit::Begin::new("cookie-1", vec![polkit::user(uid)]),
    );
    run_until(&event_loop, Duration::from_secs(20), "the request", || {
        requests.borrow().len() == 1
    });
    let request = requests.borrow()[0].clone();
    assert_eq!(request.action_id, "org.example.run");
    assert_eq!(request.message, "Authentication is needed");
    assert_eq!(request.icon_name, "dialog-password");
    assert_eq!(
        request.details,
        [("program".to_owned(), "/usr/bin/true".to_owned())]
    );
    assert_eq!(request.identities.len(), 1);
    assert_eq!(request.identities[0].kind, IdentityKind::UnixUser(uid));
    let outcomes: Rc<RefCell<Vec<PolkitOutcome>>> = Rc::default();
    {
        let outcomes = outcomes.clone();
        request
            .finished
            .connect(move |outcome| outcomes.borrow_mut().push(*outcome))
            .detach();
    }
    // The helper's lines: PAM_TEXT_INFO, then the prompt.
    run_until(&event_loop, Duration::from_secs(20), "the prompt", || {
        request.prompt.get().is_some()
    });
    assert_eq!(
        request.prompt.get(),
        Some(PolkitPrompt {
            text: "Password: ".into(),
            echo: false
        })
    );
    assert_eq!(request.info.get(), "Welcome");
    // A wrong answer: PAM's error, then a new conversation for the same identity.
    request.respond(Secret::copy_from("wrong-made-up"));
    assert!(request.busy.get());
    run_until(&event_loop, Duration::from_secs(20), "the error", || {
        request.error.get() == "Authentication failure" && request.prompt.get().is_some()
    });
    assert!(outcomes.borrow().is_empty());
    request.respond(Secret::copy_from("right-password"));
    run_until(&event_loop, Duration::from_secs(20), "the end", || {
        !outcomes.borrow().is_empty()
    });
    assert_eq!(*outcomes.borrow(), [PolkitOutcome::Authenticated]);
    let answer = wait_reply(&event_loop, &reply);
    assert_eq!(reply_error(&answer), None);
    // Cancelled by the user.
    let reply = authority.begin(
        &me,
        hypertk_svc_polkit::DEFAULT_AGENT_PATH,
        polkit::Begin::new("cookie-2", vec![polkit::user(uid)]),
    );
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the second request",
        || requests.borrow().len() == 2,
    );
    let second = requests.borrow()[1].clone();
    let ended: Rc<RefCell<Vec<PolkitOutcome>>> = Rc::default();
    {
        let ended = ended.clone();
        second
            .finished
            .connect(move |outcome| ended.borrow_mut().push(*outcome))
            .detach();
    }
    second.cancel();
    run_until(&event_loop, Duration::from_secs(20), "the cancel", || {
        !ended.borrow().is_empty()
    });
    assert_eq!(*ended.borrow(), [PolkitOutcome::Cancelled]);
    let answer = wait_reply(&event_loop, &reply);
    assert_eq!(
        reply_error(&answer).as_deref(),
        Some("org.freedesktop.PolicyKit1.Error.Cancelled")
    );
    // Cancelled by the authority.
    let reply = authority.begin(
        &me,
        hypertk_svc_polkit::DEFAULT_AGENT_PATH,
        polkit::Begin::new("cookie-3", vec![polkit::user(uid)]),
    );
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the third request",
        || requests.borrow().len() == 3,
    );
    let third = requests.borrow()[2].clone();
    let withdrawn: Rc<RefCell<Vec<PolkitOutcome>>> = Rc::default();
    {
        let withdrawn = withdrawn.clone();
        third
            .finished
            .connect(move |outcome| withdrawn.borrow_mut().push(*outcome))
            .detach();
    }
    let cancel = authority.cancel(&me, hypertk_svc_polkit::DEFAULT_AGENT_PATH, "cookie-3");
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the withdrawal",
        || !withdrawn.borrow().is_empty(),
    );
    assert_eq!(*withdrawn.borrow(), [PolkitOutcome::Cancelled]);
    assert!({
        let _ = wait_reply(&event_loop, &cancel);
        true
    });
    let answer = wait_reply(&event_loop, &reply);
    assert_eq!(
        reply_error(&answer).as_deref(),
        Some("org.freedesktop.PolicyKit1.Error.Cancelled")
    );
    // No answer ever reached the log.
    if logging {
        let log = log_lines().join("\n");
        assert!(
            !log.contains("right-password") && !log.contains("wrong-made-up"),
            "{log}"
        );
    }
}

#[test]
fn networkmanager_secrets_are_asked_answered_and_withdrawn() {
    let Some(bus) = private_bus("secrets") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let logging = capture_log();
    let fake = nm::FakeNm::start(&bus);
    let event_loop = event_loop();
    let system = event_loop.block_on(bus.connect()).unwrap().unwrap();
    let agents = agents_on(&event_loop, &system);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the registration",
        || agents.secrets_registered.get(),
    );
    let registration = &fake.calls_of("RegisterWithCapabilities")[0];
    let (identifier, capabilities): (String, u32) = registration.args();
    assert_eq!(
        (identifier.as_str(), capabilities),
        (SECRET_AGENT_IDENTIFIER, 1)
    );
    let me = system.unique_name().unwrap();
    let (requests, _keeping) = kept(&agents.secrets_requests);
    let settings = fake
        .profile_settings(&nm::profile(1))
        .expect("S1's settings");
    let get_secrets = |flags: u32| {
        let (connection, me, settings) = (fake.connection.clone(), me.clone(), settings.clone());
        std::thread::spawn(move || {
            connection.call_method(
                Some(me.as_str()),
                "/org/freedesktop/NetworkManager/SecretAgent",
                Some("org.freedesktop.NetworkManager.SecretAgent"),
                "GetSecrets",
                &(
                    settings,
                    ObjectPath::try_from(nm::profile(1)).unwrap(),
                    "802-11-wireless-security",
                    Vec::<String>::new(),
                    flags,
                ),
            )
        })
    };
    let call = get_secrets(0x1);
    run_until(&event_loop, Duration::from_secs(20), "the request", || {
        requests.borrow().len() == 1
    });
    let request = requests.borrow()[0].clone();
    assert_eq!(request.connection_name, "Home");
    assert_eq!(request.connection_uuid, nm::uuid(1));
    assert_eq!(request.ssid, "Home");
    assert_eq!(request.kind, SecretsKind::WifiPsk);
    assert!(!request.request_new);
    assert_eq!(
        request.fields,
        [SecretField {
            key: "psk".into(),
            label: "Password".into(),
            secret: true,
            initial: String::new()
        }]
    );
    request.respond(vec![("psk".into(), Secret::copy_from("hunter22-made-up"))]);
    run_until(&event_loop, Duration::from_secs(20), "the reply", || {
        call.is_finished()
    });
    let reply = call.join().unwrap().expect("the secrets");
    let secrets: nm::SettingsMap = reply.body().deserialize().unwrap();
    let psk: OwnedValue = secrets["802-11-wireless-security"]["psk"]
        .try_clone()
        .unwrap();
    assert_eq!(String::try_from(psk).unwrap(), "hunter22-made-up");
    // Asked again (REQUEST_NEW), then withdrawn by NetworkManager.
    let call = get_secrets(0x3);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the second request",
        || requests.borrow().len() == 2,
    );
    let second = requests.borrow()[1].clone();
    assert!(second.request_new);
    let withdrawn = Rc::new(std::cell::Cell::new(0));
    {
        let withdrawn = withdrawn.clone();
        second
            .cancelled
            .connect(move |()| withdrawn.set(withdrawn.get() + 1))
            .detach();
    }
    let cancel = {
        let (connection, me) = (fake.connection.clone(), me.clone());
        std::thread::spawn(move || {
            connection.call_method(
                Some(me.as_str()),
                "/org/freedesktop/NetworkManager/SecretAgent",
                Some("org.freedesktop.NetworkManager.SecretAgent"),
                "CancelGetSecrets",
                &(
                    ObjectPath::try_from(nm::profile(1)).unwrap(),
                    "802-11-wireless-security",
                ),
            )
        })
    };
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the withdrawal",
        || withdrawn.get() == 1 && call.is_finished(),
    );
    assert!(cancel.join().unwrap().is_ok());
    match call.join().unwrap() {
        Err(zbus::Error::MethodError(name, _, _)) => {
            assert_eq!(
                name.as_str(),
                "org.freedesktop.NetworkManager.SecretAgent.AgentCanceled"
            );
        }
        other => panic!("expected AgentCanceled: {:?}", other.map(|_| ())),
    }
    // Cancelled by the user.
    let call = get_secrets(0x1);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the third request",
        || requests.borrow().len() == 3,
    );
    requests.borrow()[2].cancel();
    run_until(&event_loop, Duration::from_secs(20), "the reply", || {
        call.is_finished()
    });
    match call.join().unwrap() {
        Err(zbus::Error::MethodError(name, _, _)) => {
            assert_eq!(
                name.as_str(),
                "org.freedesktop.NetworkManager.SecretAgent.UserCanceled"
            );
        }
        other => panic!("expected UserCanceled: {:?}", other.map(|_| ())),
    }
    if logging {
        let log = log_lines().join("\n");
        assert!(!log.contains("hunter22-made-up"), "{log}");
    }
}

/// A VPN plugin's `x-vpn-message:` hints reach the request (and so the secrets dialog) as its messages; the other
/// hints are its fields (SecretAgent.xml's `hints`, hypertk-svc-network's `SecretKind::Vpn`).
#[test]
fn a_vpn_request_carries_the_plugins_messages() {
    let Some(bus) = private_bus("vpnmsg") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = nm::FakeNm::start(&bus);
    let event_loop = event_loop();
    let system = event_loop.block_on(bus.connect()).unwrap().unwrap();
    let agents = agents_on(&event_loop, &system);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the registration",
        || agents.secrets_registered.get(),
    );
    let me = system.unique_name().unwrap();
    let (requests, _keeping) = kept(&agents.secrets_requests);
    let text = |value: &str| {
        hypertk_dbus::zvariant::Value::from(value)
            .try_into_owned()
            .unwrap()
    };
    let mut settings = nm::SettingsMap::new();
    settings.insert(
        "connection".into(),
        [
            ("id".to_owned(), text("Office VPN")),
            ("type".to_owned(), text("vpn")),
        ]
        .into(),
    );
    settings.insert(
        "vpn".into(),
        [(
            "service-type".to_owned(),
            text("org.freedesktop.NetworkManager.openconnect"),
        )]
        .into(),
    );
    let call = {
        let (connection, me) = (fake.connection.clone(), me.clone());
        std::thread::spawn(move || {
            connection.call_method(
                Some(me.as_str()),
                "/org/freedesktop/NetworkManager/SecretAgent",
                Some("org.freedesktop.NetworkManager.SecretAgent"),
                "GetSecrets",
                &(
                    settings,
                    ObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/9").unwrap(),
                    "vpn",
                    vec![
                        "x-vpn-message:Enter the one-time token".to_owned(),
                        "password".to_owned(),
                    ],
                    0x1u32,
                ),
            )
        })
    };
    run_until(&event_loop, Duration::from_secs(20), "the request", || {
        requests.borrow().len() == 1
    });
    let request = requests.borrow()[0].clone();
    assert_eq!(request.connection_name, "Office VPN");
    assert_eq!(
        request.kind,
        SecretsKind::Vpn {
            service: "org.freedesktop.NetworkManager.openconnect".into(),
            messages: vec!["Enter the one-time token".into()],
        }
    );
    assert_eq!(
        request.fields,
        [SecretField {
            key: "password".into(),
            label: "Password".into(),
            secret: true,
            initial: String::new()
        }]
    );
    request.cancel();
    run_until(&event_loop, Duration::from_secs(20), "the reply", || {
        call.is_finished()
    });
    assert!(call.join().unwrap().is_err(), "cancelled");
}

#[test]
fn bluez_questions_become_pairing_requests_and_their_replies() {
    let Some(bus) = private_bus("pairing") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let fake = bluez::FakeBluez::start(&bus);
    let event_loop = event_loop();
    let system = event_loop.block_on(bus.connect()).unwrap().unwrap();
    let agents = agents_on(&event_loop, &system);
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the registration",
        || agents.pairing_registered.get(),
    );
    let path = hypertk_svc_bluetooth::agent::DEFAULT_AGENT_PATH;
    assert!(
        fake.has_call(&format!("RegisterAgent {path} KeyboardDisplay")),
        "{:?}",
        fake.call_texts()
    );
    assert!(fake.has_call(&format!("RequestDefaultAgent {path}")));
    let me = system.unique_name().unwrap();
    let (requests, keeping) = kept(&agents.pairing_requests);
    let device = || ObjectPath::try_from(bluez::DEV2).unwrap();
    // RequestConfirmation: the passkey, accepted.
    let reply = fake.call_agent(&me, path, "RequestConfirmation", (device(), 4321u32));
    run_until(&event_loop, Duration::from_secs(20), "the question", || {
        requests.borrow().len() == 1
    });
    let confirm = requests.borrow()[0].clone();
    assert_eq!(confirm.device_name, "AA-BB-CC-DD-EE-02");
    assert_eq!(confirm.device_address, "AA:BB:CC:DD:EE:02");
    assert_eq!(confirm.kind.get(), PairingKind::ConfirmPasskey(4321));
    confirm.accept();
    assert!(wait_reply(&event_loop, &reply).is_ok());
    // RequestPinCode: the PIN typed.
    let reply = fake.call_agent(&me, path, "RequestPinCode", (device(),));
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the PIN question",
        || requests.borrow().len() == 2,
    );
    let pin = requests.borrow()[1].clone();
    assert_eq!(pin.kind.get(), PairingKind::RequestPinCode);
    pin.respond_pin(Secret::copy_from("1234"));
    let answer = wait_reply(&event_loop, &reply).expect("a PIN");
    assert_eq!(answer.body().deserialize::<String>().unwrap(), "1234");
    // RequestPasskey: the passkey typed.
    let reply = fake.call_agent(&me, path, "RequestPasskey", (device(),));
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "the passkey question",
        || requests.borrow().len() == 3,
    );
    requests.borrow()[2].respond_passkey(123456);
    let answer = wait_reply(&event_loop, &reply).expect("a passkey");
    assert_eq!(answer.body().deserialize::<u32>().unwrap(), 123456);
    // DisplayPasskey twice for one device: one question, updated in place; BlueZ's Cancel closes it.
    let first = fake.call_agent(&me, path, "DisplayPasskey", (device(), 7u32, 3u16));
    run_until(&event_loop, Duration::from_secs(20), "the display", || {
        requests.borrow().len() == 4
    });
    assert!(wait_reply(&event_loop, &first).is_ok());
    let display = requests.borrow()[3].clone();
    assert_eq!(
        display.kind.get(),
        PairingKind::DisplayPasskey {
            passkey: 7,
            entered: 3
        }
    );
    let cancelled = Rc::new(std::cell::Cell::new(0));
    {
        let cancelled = cancelled.clone();
        display
            .cancelled
            .connect(move |()| cancelled.set(cancelled.get() + 1))
            .detach();
    }
    let second = fake.call_agent(&me, path, "DisplayPasskey", (device(), 7u32, 4u16));
    run_until(&event_loop, Duration::from_secs(20), "the update", || {
        display.kind.get()
            == PairingKind::DisplayPasskey {
                passkey: 7,
                entered: 4,
            }
    });
    assert!(wait_reply(&event_loop, &second).is_ok());
    crate::core::nm_connections::test_support::run_for(&event_loop, Duration::from_millis(100));
    assert_eq!(requests.borrow().len(), 4, "no new question");
    assert_eq!(
        cancelled.get(),
        0,
        "the replaced request's cancel is ignored"
    );
    let cancel = fake.call_agent(&me, path, "Cancel", ());
    run_until(
        &event_loop,
        Duration::from_secs(20),
        "BlueZ's cancel",
        || cancelled.get() == 1,
    );
    assert!(wait_reply(&event_loop, &cancel).is_ok());
    // A question nobody keeps is cancelled by the adapter.
    drop(keeping);
    drop(requests);
    let reply = fake.call_agent(&me, path, "RequestAuthorization", (device(),));
    match wait_reply(&event_loop, &reply) {
        Err(zbus::Error::MethodError(name, _, _)) => {
            assert_eq!(name.as_str(), "org.bluez.Error.Canceled")
        }
        other => panic!("expected Canceled: {:?}", other.map(|_| ())),
    }
}
