// hyper-shell, no QML counterpart: fake system services for p2-osd-power-tray-dialogs' rig tests, on the test's private
// bus that the shell under test uses as its system bus (tests/common's `system_bus_address`, which a shell start gives
// the shell as `DBUS_SYSTEM_BUS_ADDRESS`; it exists before the start, so a fake owns its name before the shell looks):
// polkit's Authority, NetworkManager's AgentManager, BlueZ's AgentManager1 with one adapter and one device, logind's
// power actions, and a StatusNotifierItem (on the rig's bus, the shell's session bus).
// Written from the interface descriptions, as HyperTK's fakes are (crates/svc-polkit, svc-network and svc-bluetooth
// tests/support): polkit 128's data/org.freedesktop.PolicyKit1.Authority.xml and ...AuthenticationAgent.xml,
// NetworkManager's org.freedesktop.NetworkManager.AgentManager.xml and ...SecretAgent.xml, BlueZ 5.88's
// doc/org.bluez.AgentManager.rst, org.bluez.Agent.rst, org.bluez.Adapter.rst and org.bluez.Device.rst,
// org.freedesktop.login1(5), and the StatusNotifierItem specification (freedesktop.org, kde.org's
// StatusNotifierItem and StatusNotifierWatcher). Raw message handlers on `zbus::blocking` connections, each on a
// thread of its own, recording every call with its sender; never a real service.
//
// Owner: p2-osd-power-tray-dialogs.

#![allow(
    dead_code,
    reason = "shared by tests/rig_osd_power_tray.rs and tests/rig_dialogs.rs, each of which uses a part"
)]

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zbus::message::Type as MessageType;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

pub type Reply = Result<zbus::Message, zbus::Error>;

/// A call a fake received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub sender: String,
    pub text: String,
}

/// What a fake's handler is given.
pub struct Incoming<'a> {
    pub connection: &'a zbus::blocking::Connection,
    pub message: &'a zbus::Message,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub sender: String,
    calls: &'a Mutex<Vec<Call>>,
}

impl Incoming<'_> {
    pub fn record(&self, text: String) {
        self.calls.lock().unwrap().push(Call {
            sender: self.sender.clone(),
            text,
        });
    }

    pub fn reply<B>(&self, body: &B)
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let _ = self.connection.reply(&self.message.header(), body);
    }

    pub fn error(&self, name: &str) {
        let _ = self
            .connection
            .reply_error(&self.message.header(), name, &"fake service");
    }

    pub fn unknown(&self) {
        self.error("org.freedesktop.DBus.Error.UnknownMethod");
    }
}

type Handler = Box<dyn Fn(&Incoming<'_>) + Send + 'static>;

/// A fake service: one connection on the rig's bus owning `names`.
pub struct Fake {
    pub connection: zbus::blocking::Connection,
    calls: Arc<Mutex<Vec<Call>>>,
    /// The test's private system bus, held for a fake system service ([`crate::common::system_bus`]); dropped after
    /// the connection.
    _bus: Option<Arc<hypertk_dbus::testing::PrivateBus>>,
}

impl Fake {
    /// A fake system service: owns `names` on the shell's system bus ([`crate::common::system_bus_address`]); may start
    /// before the shell.
    pub fn start(names: &[&str], handler: Handler) -> Fake {
        let bus = crate::common::system_bus();
        let mut fake = Fake::start_on(bus.address(), names, handler);
        fake._bus = Some(bus);
        fake
    }

    /// A fake service owning `names` on the bus at `address`.
    pub fn start_on(address: &str, names: &[&str], handler: Handler) -> Fake {
        let connection = zbus::blocking::connection::Builder::address(address)
            .expect("the bus's address")
            .build()
            .expect("connect to the bus");
        for name in names {
            connection
                .request_name(*name)
                .unwrap_or_else(|error| panic!("own {name}: {error}"));
        }
        let calls: Arc<Mutex<Vec<Call>>> = Arc::default();
        let (worker, seen) = (connection.clone(), calls.clone());
        let messages = zbus::blocking::MessageIterator::from(&connection);
        std::thread::spawn(move || {
            for message in messages {
                let Ok(message) = message else { break };
                if message.message_type() != MessageType::MethodCall {
                    continue;
                }
                let header = message.header();
                let incoming = Incoming {
                    connection: &worker,
                    message: &message,
                    path: header.path().map(|p| p.to_string()).unwrap_or_default(),
                    interface: header
                        .interface()
                        .map(|i| i.to_string())
                        .unwrap_or_default(),
                    member: header.member().map(|m| m.to_string()).unwrap_or_default(),
                    sender: header.sender().map(|s| s.to_string()).unwrap_or_default(),
                    calls: &seen,
                };
                handler(&incoming);
            }
        });
        Fake {
            connection,
            calls,
            _bus: None,
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The first call whose text starts with `prefix`, waited for (bounded).
    pub fn wait_call(&self, prefix: &str, timeout: Duration) -> Option<Call> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(call) = self
                .calls()
                .into_iter()
                .find(|call| call.text.starts_with(prefix))
            {
                return Some(call);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// A call to another client on a thread of its own; the reply arrives on the receiver.
    pub fn call<B>(
        &self,
        destination: &str,
        path: &str,
        interface: &str,
        method: &str,
        body: B,
    ) -> Receiver<Reply>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Send + 'static,
    {
        let (sender, receiver) = channel();
        let connection = self.connection.clone();
        let (destination, path, interface, method) = (
            destination.to_owned(),
            path.to_owned(),
            interface.to_owned(),
            method.to_owned(),
        );
        std::thread::spawn(move || {
            let reply = connection.call_method(
                Some(destination.as_str()),
                path.as_str(),
                Some(interface.as_str()),
                method.as_str(),
                &body,
            );
            let _ = sender.send(reply);
        });
        receiver
    }
}

/// The error name of a failed call, "" for a reply.
pub fn error_name(reply: &Reply) -> String {
    match reply {
        Ok(_) => String::new(),
        Err(zbus::Error::MethodError(name, _, _)) => name.to_string(),
        Err(other) => format!("{other}"),
    }
}

pub fn value<'a>(v: impl Into<Value<'a>>) -> OwnedValue {
    v.into().try_into_owned().expect("a plain value")
}

// ---------------------------------------------------------------------------------------------------------------------
// polkit

type PolkitStruct = (String, HashMap<String, OwnedValue>);

/// `("unix-user", {"uid": <u>})`.
pub fn unix_user(uid: u32) -> PolkitStruct {
    (
        String::from("unix-user"),
        HashMap::from([(String::from("uid"), value(uid))]),
    )
}

/// The fake polkitd: `RegisterAuthenticationAgent` (`Register path=<path>`), `UnregisterAuthenticationAgent`,
/// `AuthenticationAgentResponse2` (`Response cookie=<cookie>`).
pub fn polkit() -> Fake {
    Fake::start(
        &["org.freedesktop.PolicyKit1"],
        Box::new(|call| {
            let body = call.message.body();
            match (call.path.as_str(), call.member.as_str()) {
                ("/org/freedesktop/PolicyKit1/Authority", "RegisterAuthenticationAgent") => {
                    let (_subject, _locale, path): (PolkitStruct, String, String) = body
                        .deserialize()
                        .expect("RegisterAuthenticationAgent's arguments");
                    call.record(format!("Register path={path}"));
                    call.reply(&());
                }
                ("/org/freedesktop/PolicyKit1/Authority", "UnregisterAuthenticationAgent") => {
                    call.record("Unregister".to_owned());
                    call.reply(&());
                }
                ("/org/freedesktop/PolicyKit1/Authority", "AuthenticationAgentResponse2") => {
                    let (_uid, cookie, _identity): (u32, String, PolkitStruct) = body
                        .deserialize()
                        .expect("AuthenticationAgentResponse2's arguments");
                    call.record(format!("Response cookie={cookie}"));
                    call.reply(&());
                }
                _ => call.unknown(),
            }
        }),
    )
}

pub const POLKIT_AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";

/// `BeginAuthentication(action_id, message, icon_name, details, cookie, identities)` on the agent.
pub fn begin_authentication(
    fake: &Fake,
    agent: &str,
    path: &str,
    cookie: &str,
    uid: u32,
) -> Receiver<Reply> {
    fake.call(
        agent,
        path,
        POLKIT_AGENT,
        "BeginAuthentication",
        (
            String::from("org.example.rig"),
            String::from("Authentication is needed to run a rig test"),
            String::from("dialog-password"),
            HashMap::<String, String>::new(),
            cookie.to_owned(),
            vec![unix_user(uid)],
        ),
    )
}

/// `CancelAuthentication(cookie)` on the agent.
pub fn cancel_authentication(
    fake: &Fake,
    agent: &str,
    path: &str,
    cookie: &str,
) -> Receiver<Reply> {
    fake.call(
        agent,
        path,
        POLKIT_AGENT,
        "CancelAuthentication",
        (cookie.to_owned(),),
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// NetworkManager

pub const SECRET_AGENT: &str = "org.freedesktop.NetworkManager.SecretAgent";
pub const SECRET_AGENT_PATH: &str = "/org/freedesktop/NetworkManager/SecretAgent";

type SettingsMap = HashMap<String, HashMap<String, OwnedValue>>;

/// The fake NetworkManager: the AgentManager only (`Register <identifier>`); everything else is unknown.
pub fn network_manager() -> Fake {
    Fake::start(
        &["org.freedesktop.NetworkManager"],
        Box::new(|call| {
            let body = call.message.body();
            match (call.path.as_str(), call.member.as_str()) {
                ("/org/freedesktop/NetworkManager/AgentManager", "Register") => {
                    let (identifier,): (String,) = body.deserialize().expect("Register's argument");
                    call.record(format!("Register {identifier}"));
                    call.reply(&());
                }
                ("/org/freedesktop/NetworkManager/AgentManager", "RegisterWithCapabilities") => {
                    let (identifier, _capabilities): (String, u32) = body
                        .deserialize()
                        .expect("RegisterWithCapabilities' arguments");
                    call.record(format!("Register {identifier}"));
                    call.reply(&());
                }
                ("/org/freedesktop/NetworkManager/AgentManager", "Unregister") => {
                    call.record("Unregister".to_owned());
                    call.reply(&());
                }
                _ => call.unknown(),
            }
        }),
    )
}

/// `GetSecrets` for a WPA-PSK Wi-Fi profile, interaction allowed (`NM_SECRET_AGENT_GET_SECRETS_FLAG_ALLOW_INTERACTION`
/// = 0x1).
pub fn get_wifi_secrets(fake: &Fake, agent: &str, ssid: &str) -> Receiver<Reply> {
    let connection: SettingsMap = HashMap::from([
        (
            String::from("connection"),
            HashMap::from([
                (String::from("id"), value(ssid)),
                (
                    String::from("uuid"),
                    value("0b5a3c4e-8f00-4c1e-9b11-7a1f00000001"),
                ),
                (String::from("type"), value("802-11-wireless")),
            ]),
        ),
        (
            String::from("802-11-wireless"),
            HashMap::from([(String::from("ssid"), value(ssid.as_bytes().to_vec()))]),
        ),
        (
            String::from("802-11-wireless-security"),
            HashMap::from([(String::from("key-mgmt"), value("wpa-psk"))]),
        ),
    ]);
    fake.call(
        agent,
        SECRET_AGENT_PATH,
        SECRET_AGENT,
        "GetSecrets",
        (
            connection,
            ObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/1")
                .expect("a path")
                .into_owned(),
            String::from("802-11-wireless-security"),
            Vec::<String>::new(),
            1u32,
        ),
    )
}

/// `CancelGetSecrets(connection_path, setting_name)`.
pub fn cancel_get_secrets(fake: &Fake, agent: &str) -> Receiver<Reply> {
    fake.call(
        agent,
        SECRET_AGENT_PATH,
        SECRET_AGENT,
        "CancelGetSecrets",
        (
            ObjectPath::try_from("/org/freedesktop/NetworkManager/Settings/1")
                .expect("a path")
                .into_owned(),
            String::from("802-11-wireless-security"),
        ),
    )
}

/// The `psk` of a `GetSecrets` reply.
pub fn psk_of(reply: &zbus::Message) -> Option<String> {
    let (settings,): (SettingsMap,) = reply.body().deserialize().ok()?;
    let value = settings.get("802-11-wireless-security")?.get("psk")?;
    String::try_from(value.try_clone().ok()?).ok()
}

// ---------------------------------------------------------------------------------------------------------------------
// BlueZ

pub const ADAPTER_PATH: &str = "/org/bluez/hci0";
pub const DEVICE_PATH: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01";
pub const DEVICE_ALIAS: &str = "Rig Headphones";
pub const BLUEZ_AGENT: &str = "org.bluez.Agent1";

fn adapter_props() -> HashMap<String, OwnedValue> {
    HashMap::from([
        (String::from("Address"), value("00:11:22:33:44:55")),
        (String::from("Alias"), value("rig")),
        (String::from("Name"), value("rig")),
        (String::from("Powered"), value(true)),
        (String::from("Discovering"), value(false)),
        (String::from("Pairable"), value(true)),
    ])
}

fn device_props() -> HashMap<String, OwnedValue> {
    HashMap::from([
        (String::from("Address"), value("AA:BB:CC:DD:EE:01")),
        (String::from("Alias"), value(DEVICE_ALIAS)),
        (String::from("Name"), value(DEVICE_ALIAS)),
        (String::from("Icon"), value("audio-headset")),
        (String::from("Paired"), value(false)),
        (String::from("Bonded"), value(false)),
        (String::from("Trusted"), value(false)),
        (String::from("Connected"), value(false)),
        (
            String::from("Adapter"),
            value(ObjectPath::try_from(ADAPTER_PATH).expect("a path")),
        ),
    ])
}

/// The fake BlueZ: the AgentManager1 (`RegisterAgent <path> <capability>`, `RequestDefaultAgent`), the ObjectManager
/// with hci0 and one device, their properties.
pub fn bluez() -> Fake {
    Fake::start(
        &["org.bluez"],
        Box::new(|call| {
            let body = call.message.body();
            let objects =
                || -> HashMap<ObjectPath<'static>, HashMap<String, HashMap<String, OwnedValue>>> {
                    HashMap::from([
                        (
                            ObjectPath::try_from(ADAPTER_PATH).expect("a path"),
                            HashMap::from([(String::from("org.bluez.Adapter1"), adapter_props())]),
                        ),
                        (
                            ObjectPath::try_from(DEVICE_PATH).expect("a path"),
                            HashMap::from([(String::from("org.bluez.Device1"), device_props())]),
                        ),
                    ])
                };
            let props_of = |path: &str, interface: &str| match (path, interface) {
                (ADAPTER_PATH, "org.bluez.Adapter1") => Some(adapter_props()),
                (DEVICE_PATH, "org.bluez.Device1") => Some(device_props()),
                _ => None,
            };
            match (
                call.path.as_str(),
                call.interface.as_str(),
                call.member.as_str(),
            ) {
                ("/org/bluez", "org.bluez.AgentManager1", "RegisterAgent") => {
                    let (path, capability): (ObjectPath<'_>, String) =
                        body.deserialize().expect("RegisterAgent's arguments");
                    call.record(format!("RegisterAgent {path} {capability}"));
                    call.reply(&());
                }
                ("/org/bluez", "org.bluez.AgentManager1", "RequestDefaultAgent") => {
                    call.record("RequestDefaultAgent".to_owned());
                    call.reply(&());
                }
                ("/org/bluez", "org.bluez.AgentManager1", "UnregisterAgent") => {
                    call.record("UnregisterAgent".to_owned());
                    call.reply(&());
                }
                ("/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects") => {
                    call.reply(&(objects(),));
                }
                (path, "org.freedesktop.DBus.Properties", "GetAll") => {
                    let (interface,): (String,) = body.deserialize().expect("GetAll's argument");
                    match props_of(path, &interface) {
                        Some(props) => call.reply(&(props,)),
                        None => call.error("org.freedesktop.DBus.Error.UnknownInterface"),
                    }
                }
                (path, "org.freedesktop.DBus.Properties", "Get") => {
                    let (interface, name): (String, String) =
                        body.deserialize().expect("Get's arguments");
                    match props_of(path, &interface)
                        .and_then(|props| props.get(&name).and_then(|v| v.try_clone().ok()))
                    {
                        Some(found) => call.reply(&(found,)),
                        None => call.error("org.freedesktop.DBus.Error.UnknownProperty"),
                    }
                }
                _ => call.unknown(),
            }
        }),
    )
}

/// `RequestConfirmation(device, passkey)` on the agent.
pub fn request_confirmation(fake: &Fake, agent: &str, path: &str, passkey: u32) -> Receiver<Reply> {
    fake.call(
        agent,
        path,
        BLUEZ_AGENT,
        "RequestConfirmation",
        (
            ObjectPath::try_from(DEVICE_PATH)
                .expect("a path")
                .into_owned(),
            passkey,
        ),
    )
}

/// BlueZ's `Cancel()` on the agent.
pub fn cancel_pairing(fake: &Fake, agent: &str, path: &str) -> Receiver<Reply> {
    fake.call(agent, path, BLUEZ_AGENT, "Cancel", ())
}

// ---------------------------------------------------------------------------------------------------------------------
// logind

/// The fake logind: `PowerOff`, `Reboot`, `Suspend` (`PowerOff interactive=<b>`); everything else unknown.
pub fn logind() -> Fake {
    Fake::start(
        &["org.freedesktop.login1"],
        Box::new(|call| {
            let body = call.message.body();
            match (call.path.as_str(), call.member.as_str()) {
                ("/org/freedesktop/login1", member @ ("PowerOff" | "Reboot" | "Suspend")) => {
                    let (interactive,): (bool,) =
                        body.deserialize().expect("the action's argument");
                    call.record(format!("{member} interactive={interactive}"));
                    call.reply(&());
                }
                _ => call.unknown(),
            }
        }),
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// StatusNotifierItem

pub const ITEM_PATH: &str = "/StatusNotifierItem";
pub const MENU_PATH: &str = "/MenuBar";

/// A solid ARGB32 pixmap (`a(iiay)`, network byte order) of `size` px.
fn pixmap(size: i32, argb: [u8; 4]) -> Vec<(i32, i32, Vec<u8>)> {
    let pixels: Vec<u8> = (0..size * size).flat_map(|_| argb).collect();
    vec![(size, size, pixels)]
}

/// A fake tray item owning `name`: `org.kde.StatusNotifierItem` at `/StatusNotifierItem` (status Active, a solid
/// pixmap of colour `argb`, a menu at `/MenuBar` with two entries) and `com.canonical.dbusmenu`; it registers with the
/// watcher once one answers (`RegisterStatusNotifierItem`). On the rig's bus (the shell's session bus), so a shell
/// must run.
pub fn tray_item(name: &str, argb: [u8; 4]) -> Fake {
    let item_props = move || -> HashMap<String, OwnedValue> {
        HashMap::from([
            (String::from("Category"), value("ApplicationStatus")),
            (String::from("Id"), value("rig-tray-item")),
            (String::from("Title"), value("Rig Tray Item")),
            (String::from("Status"), value("Active")),
            (String::from("IconName"), value("")),
            (String::from("IconPixmap"), value(pixmap(22, argb))),
            (String::from("ItemIsMenu"), value(false)),
            (
                String::from("Menu"),
                value(ObjectPath::try_from(MENU_PATH).expect("a path")),
            ),
        ])
    };
    Fake::start_on(
        &crate::common::rig_bus(),
        &[name],
        Box::new(move |call| {
            let body = call.message.body();
            match (
                call.path.as_str(),
                call.interface.as_str(),
                call.member.as_str(),
            ) {
                (ITEM_PATH, "org.freedesktop.DBus.Properties", "GetAll") => {
                    call.reply(&(item_props(),));
                }
                (ITEM_PATH, "org.freedesktop.DBus.Properties", "Get") => {
                    let (_interface, name): (String, String) =
                        body.deserialize().expect("Get's arguments");
                    match item_props().remove(&name) {
                        Some(found) => call.reply(&(found,)),
                        None => call.error("org.freedesktop.DBus.Error.UnknownProperty"),
                    }
                }
                (MENU_PATH, "com.canonical.dbusmenu", "AboutToShow") => {
                    call.record("AboutToShow".to_owned());
                    call.reply(&(false,));
                }
                (MENU_PATH, "com.canonical.dbusmenu", "GetLayout") => {
                    call.record("GetLayout".to_owned());
                    type Layout = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
                    let entry = |id: i32, label: &str| -> OwnedValue {
                        let layout: Layout = (
                            id,
                            HashMap::from([(String::from("label"), value(label))]),
                            Vec::new(),
                        );
                        value(Value::from(zbus::zvariant::Structure::from(layout)))
                    };
                    let root: Layout = (
                        0,
                        HashMap::from([(String::from("children-display"), value("submenu"))]),
                        vec![entry(1, "Rig Entry"), entry(2, "Quit")],
                    );
                    call.reply(&(1u32, root));
                }
                (MENU_PATH, "com.canonical.dbusmenu", "Event") => {
                    let (id, event, _data, _time): (i32, String, OwnedValue, u32) =
                        body.deserialize().expect("Event's arguments");
                    call.record(format!("Event {id} {event}"));
                    call.reply(&());
                }
                _ => call.unknown(),
            }
        }),
    )
}

/// `RegisterStatusNotifierItem(service)` on the watcher, retried until a watcher answers (bounded).
pub fn register_tray_item(fake: &Fake, service: &str, timeout: Duration) -> bool {
    let end = Instant::now() + timeout;
    loop {
        let reply = fake.connection.call_method(
            Some("org.kde.StatusNotifierWatcher"),
            "/StatusNotifierWatcher",
            Some("org.kde.StatusNotifierWatcher"),
            "RegisterStatusNotifierItem",
            &(service.to_owned(),),
        );
        if reply.is_ok() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}
