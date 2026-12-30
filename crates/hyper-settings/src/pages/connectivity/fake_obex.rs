// hyper-shell, no QML counterpart: a fake obexd on a private bus standing in for the session bus (the real OBEX daemon
// and the machine's Bluetooth devices are never touched), for the Bluetooth page's "Send file" tests.
//
// Written from BlueZ's `org.bluez.obex.Client`, `.ObjectPush` and `.Transfer` interface descriptions (method signatures,
// the `Target` of a session, the transfer's `Status` values `queued`, `active`, `suspended`, `complete`, `error`) and
// the D-Bus specification (`Properties`). A raw message handler on a `zbus::blocking` connection records every call.
//
// Owner: settings-connectivity.

#![allow(dead_code, reason = "each test uses part of the fake")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::message::Type as MessageType;

pub const NAME: &str = "org.bluez.obex";
pub const CLIENT_PATH: &str = "/org/bluez/obex";
pub const CLIENT: &str = "org.bluez.obex.Client1";
pub const OBJECT_PUSH: &str = "org.bluez.obex.ObjectPush1";
pub const TRANSFER: &str = "org.bluez.obex.Transfer1";
pub const SESSION: &str = "/org/bluez/obex/client/session0";
pub const TRANSFER0: &str = "/org/bluez/obex/client/session0/transfer0";

/// What the transfer ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// `complete`.
    Complete,
    /// `error`.
    Error,
    /// It stays `active` for ever.
    Never,
}

struct State {
    calls: Vec<String>,
    status: String,
    ending: Ending,
    /// Method name to the error name its next call is answered with.
    failures: HashMap<String, String>,
}

struct Shared {
    connection: zbus::blocking::Connection,
    state: Mutex<State>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The fake obexd.
pub struct FakeObex {
    shared: Arc<Shared>,
}

impl FakeObex {
    /// Owns `org.bluez.obex` on `bus`; the transfer ends with `ending` a moment after it starts.
    pub fn start(bus: &PrivateBus, ending: Ending) -> FakeObex {
        let connection = bus.blocking_connection().expect("connect the fake");
        let shared = Arc::new(Shared {
            connection: connection.clone(),
            state: Mutex::new(State {
                calls: Vec::new(),
                status: "queued".to_owned(),
                ending,
                failures: HashMap::new(),
            }),
        });
        let messages = zbus::blocking::MessageIterator::from(&connection);
        connection.request_name(NAME).expect("own the name");
        let worker = shared.clone();
        std::thread::spawn(move || {
            for message in messages {
                let Ok(message) = message else { break };
                if message.message_type() == MessageType::MethodCall {
                    handle(&worker, message);
                }
            }
        });
        FakeObex { shared }
    }

    /// The calls so far, as `Member args`.
    pub fn calls(&self) -> Vec<String> {
        self.shared.state().calls.clone()
    }

    /// How many calls start with `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.calls()
            .iter()
            .filter(|call| call.starts_with(prefix))
            .count()
    }

    /// The next call of `method` is answered with this error name.
    pub fn fail_next(&self, method: &str, error: &str) {
        self.shared
            .state()
            .failures
            .insert(method.to_owned(), error.to_owned());
    }
}

fn handle(shared: &Arc<Shared>, message: zbus::Message) {
    let header = message.header();
    let path = header.path().map(|p| p.to_string()).unwrap_or_default();
    let interface = header
        .interface()
        .map(|i| i.to_string())
        .unwrap_or_default();
    let member = header.member().map(|m| m.to_string()).unwrap_or_default();
    let connection = &shared.connection;
    let body = message.body();
    let failure = shared.state().failures.remove(&member);
    let fail = |name: &str| {
        connection
            .reply_error(&header, name.to_owned(), &"injected failure")
            .unwrap();
    };
    match (interface.as_str(), member.as_str()) {
        (CLIENT, "CreateSession") => {
            let (destination, args): (String, HashMap<String, OwnedValue>) =
                body.deserialize().unwrap();
            let target = args
                .get("Target")
                .and_then(|value| <&str>::try_from(value).ok())
                .unwrap_or("")
                .to_owned();
            shared
                .state()
                .calls
                .push(format!("CreateSession {destination} {target}"));
            match failure {
                Some(error) => fail(&error),
                None => connection
                    .reply(&header, &(OwnedObjectPath::try_from(SESSION).unwrap(),))
                    .unwrap(),
            }
        }
        (CLIENT, "RemoveSession") => {
            let (session,): (OwnedObjectPath,) = body.deserialize().unwrap();
            shared
                .state()
                .calls
                .push(format!("RemoveSession {session}"));
            connection.reply(&header, &()).unwrap();
        }
        (OBJECT_PUSH, "SendFile") => {
            let (file,): (String,) = body.deserialize().unwrap();
            shared.state().calls.push(format!("SendFile {path} {file}"));
            if let Some(error) = failure {
                fail(&error);
                return;
            }
            let ending = {
                let mut state = shared.state();
                state.status = "queued".to_owned();
                state.ending
            };
            let properties: HashMap<String, OwnedValue> = HashMap::from([
                (
                    "Status".to_owned(),
                    OwnedValue::try_from(Value::from("queued")).unwrap(),
                ),
                (
                    "Name".to_owned(),
                    OwnedValue::try_from(Value::from(
                        file.rsplit('/').next().unwrap_or("").to_owned(),
                    ))
                    .unwrap(),
                ),
            ]);
            connection
                .reply(
                    &header,
                    &(OwnedObjectPath::try_from(TRANSFER0).unwrap(), properties),
                )
                .unwrap();
            // The other device answers its question a moment later, then the transfer ends.
            let shared = shared.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                shared.state().status = "active".to_owned();
                std::thread::sleep(Duration::from_millis(250));
                match ending {
                    Ending::Complete => shared.state().status = "complete".to_owned(),
                    Ending::Error => shared.state().status = "error".to_owned(),
                    Ending::Never => {}
                }
            });
        }
        (TRANSFER, "Cancel") => {
            shared.state().calls.push(format!("Cancel {path}"));
            shared.state().status = "error".to_owned();
            connection.reply(&header, &()).unwrap();
        }
        ("org.freedesktop.DBus.Properties", "Get") => {
            let (interface, name): (String, String) = body.deserialize().unwrap();
            if path == TRANSFER0 && interface == TRANSFER && name == "Status" {
                let status = shared.state().status.clone();
                connection
                    .reply(
                        &header,
                        &(OwnedValue::try_from(Value::from(status)).unwrap(),),
                    )
                    .unwrap();
            } else {
                fail("org.freedesktop.DBus.Error.UnknownProperty");
            }
        }
        _ => fail("org.freedesktop.DBus.Error.UnknownMethod"),
    }
}
