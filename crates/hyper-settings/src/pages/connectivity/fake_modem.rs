// hyper-shell, no QML counterpart: a fake ModemManager on a private bus standing in for the system bus (the real
// ModemManager and the machine's modems are never touched), for the Mobile Network page's tests.
//
// Written from ModemManager's D-Bus interface descriptions (the dbus-1 interface files `org.freedesktop.ModemManager1.*`:
// property names and types, method signatures) and the D-Bus specification (`ObjectManager`, `Properties`). It is a raw
// message handler on a `zbus::blocking` connection, so that every call is recorded.
//
// Owner: settings-connectivity.

#![allow(dead_code, reason = "each test uses part of the fake")]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::message::Type as MessageType;

pub const MODEM: &str = "org.freedesktop.ModemManager1.Modem";
pub const MODEM_3GPP: &str = "org.freedesktop.ModemManager1.Modem.Modem3gpp";
pub const SIM: &str = "org.freedesktop.ModemManager1.Sim";
pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
pub const NAME: &str = "org.freedesktop.ModemManager1";
pub const ROOT: &str = "/org/freedesktop/ModemManager1";
pub const MODEM0: &str = "/org/freedesktop/ModemManager1/Modem/0";
pub const SIM0: &str = "/org/freedesktop/ModemManager1/SIM/0";

type Properties = BTreeMap<String, OwnedValue>;
type Interfaces = BTreeMap<String, Properties>;

pub fn ov<'a>(value: impl Into<Value<'a>>) -> OwnedValue {
    value
        .into()
        .try_into()
        .expect("a value without file descriptors")
}

fn props(pairs: Vec<(&str, OwnedValue)>) -> Properties {
    pairs
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

fn object_path(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

/// A call the fake received: `Member path args`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub text: String,
}

struct State {
    objects: BTreeMap<String, Interfaces>,
    calls: Vec<Call>,
    /// What `Scan` answers: (status, long name, short name, code, access technology).
    scan: Vec<(u32, String, String, String, u32)>,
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

/// The fake ModemManager.
pub struct FakeModem {
    shared: Arc<Shared>,
}

/// One registered LTE modem with a ready SIM: the fixture.
pub fn fixture() -> BTreeMap<String, Interfaces> {
    let mut objects = BTreeMap::new();
    let modem = props(vec![
        ("Sim", ov(object_path(SIM0))),
        ("Manufacturer", ov("Acme")),
        ("Model", ov("LTE-1")),
        ("Revision", ov("FW 1.2")),
        ("PrimaryPort", ov("cdc-wdm0")),
        (
            "Ports",
            ov(vec![
                ("cdc-wdm0".to_owned(), 5u32),
                ("wwan0".to_owned(), 2u32),
            ]),
        ),
        ("EquipmentIdentifier", ov("353000000000001")),
        // MMModemLock: 1 is "none".
        ("UnlockRequired", ov(1u32)),
        (
            "UnlockRetries",
            ov(HashMap::<u32, u32>::from([(2u32, 3u32)])),
        ),
        // MMModemState: 8 is registered.
        ("State", ov(8i32)),
        // MMModemAccessTechnology: 1 << 14 is LTE.
        ("AccessTechnologies", ov(1u32 << 14)),
        ("SignalQuality", ov((72u32, true))),
        ("OwnNumbers", ov(vec!["+15550100".to_owned()])),
        // MMModemMode: 2G 2, 3G 4, 4G 8: (allowed, preferred).
        (
            "SupportedModes",
            ov(vec![(14u32, 8u32), (14u32, 4u32), (8u32, 0u32)]),
        ),
        ("CurrentModes", ov((14u32, 8u32))),
    ]);
    let three_gpp = props(vec![
        ("Imei", ov("353000000000001")),
        // MMModem3gppRegistrationState: 1 is home.
        ("RegistrationState", ov(1u32)),
        ("OperatorCode", ov("26001")),
        ("OperatorName", ov("Example Mobile")),
    ]);
    objects.insert(
        MODEM0.to_owned(),
        BTreeMap::from([
            (MODEM.to_owned(), modem),
            (MODEM_3GPP.to_owned(), three_gpp),
        ]),
    );
    objects.insert(
        SIM0.to_owned(),
        BTreeMap::from([(
            SIM.to_owned(),
            props(vec![
                ("Active", ov(true)),
                ("SimIdentifier", ov("89000000000000000001")),
                ("OperatorName", ov("Example Mobile")),
            ]),
        )]),
    );
    objects
}

impl FakeModem {
    /// Owns `org.freedesktop.ModemManager1` on `bus` with the fixture.
    pub fn start(bus: &PrivateBus) -> FakeModem {
        FakeModem::start_with(bus, fixture())
    }

    /// Owns the name with these objects (none: a ModemManager without modems).
    pub fn start_with(bus: &PrivateBus, objects: BTreeMap<String, Interfaces>) -> FakeModem {
        let connection = bus.blocking_connection().expect("connect the fake");
        let shared = Arc::new(Shared {
            connection: connection.clone(),
            state: Mutex::new(State {
                objects,
                calls: Vec::new(),
                scan: vec![
                    (
                        2,
                        "Example Mobile".into(),
                        "Example".into(),
                        "26001".into(),
                        1 << 14,
                    ),
                    (
                        1,
                        "Other Net".into(),
                        "Other".into(),
                        "26002".into(),
                        1 << 5,
                    ),
                    (
                        3,
                        "Closed Net".into(),
                        "Closed".into(),
                        "26003".into(),
                        1 << 14,
                    ),
                ],
                failures: HashMap::new(),
            }),
        });
        // The iterator exists before the name is requested: no call is missed.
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
        FakeModem { shared }
    }

    /// The calls so far, as `Member path args`.
    pub fn calls(&self) -> Vec<String> {
        self.shared
            .state()
            .calls
            .iter()
            .map(|call| call.text.clone())
            .collect()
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

    /// Changes a property and announces it.
    pub fn set_property(&self, path: &str, interface: &str, name: &str, value: OwnedValue) {
        set_and_announce(&self.shared, path, interface, name, value);
    }

    /// A property as the fake holds it now.
    pub fn property(&self, path: &str, interface: &str, name: &str) -> Option<OwnedValue> {
        self.shared
            .state()
            .objects
            .get(path)?
            .get(interface)?
            .get(name)
            .and_then(|value| value.try_clone().ok())
    }

    /// Releases the name: ModemManager leaves the bus.
    pub fn release_name(&self) {
        self.shared.connection.release_name(NAME).unwrap();
    }

    /// Removes the modem and announces it.
    pub fn remove_object(&self, path: &str) {
        let names: Vec<String> = self
            .shared
            .state()
            .objects
            .remove(path)
            .map(|interfaces| interfaces.keys().cloned().collect())
            .unwrap_or_default();
        self.shared
            .connection
            .emit_signal(
                None::<&str>,
                ROOT,
                OBJECT_MANAGER,
                "InterfacesRemoved",
                &(ObjectPath::try_from(path).unwrap(), names),
            )
            .unwrap();
    }
}

fn set_and_announce(shared: &Shared, path: &str, interface: &str, name: &str, value: OwnedValue) {
    {
        let mut state = shared.state();
        state
            .objects
            .entry(path.to_owned())
            .or_default()
            .entry(interface.to_owned())
            .or_default()
            .insert(name.to_owned(), value.try_clone().unwrap());
    }
    let changed: HashMap<&str, &OwnedValue> = HashMap::from([(name, &value)]);
    shared
        .connection
        .emit_signal(
            None::<&str>,
            path,
            PROPERTIES,
            "PropertiesChanged",
            &(interface, changed, Vec::<&str>::new()),
        )
        .unwrap();
}

fn record(shared: &Shared, text: String) {
    shared.state().calls.push(Call { text });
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
        (OBJECT_MANAGER, "GetManagedObjects") => {
            let objects: HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>> =
                shared
                    .state()
                    .objects
                    .iter()
                    .map(|(path, interfaces)| {
                        (
                            object_path(path),
                            interfaces
                                .iter()
                                .map(|(name, properties)| {
                                    (
                                        name.clone(),
                                        properties
                                            .iter()
                                            .map(|(key, value)| {
                                                (key.clone(), value.try_clone().unwrap())
                                            })
                                            .collect(),
                                    )
                                })
                                .collect(),
                        )
                    })
                    .collect();
            connection.reply(&header, &objects).unwrap();
        }
        (PROPERTIES, "GetAll") => {
            let (interface,): (String,) = body.deserialize().unwrap();
            let all: HashMap<String, OwnedValue> = shared
                .state()
                .objects
                .get(&path)
                .and_then(|object| object.get(&interface))
                .map(|properties| {
                    properties
                        .iter()
                        .map(|(key, value)| (key.clone(), value.try_clone().unwrap()))
                        .collect()
                })
                .unwrap_or_default();
            connection.reply(&header, &(all,)).unwrap();
        }
        (PROPERTIES, "Get") => {
            let (interface, name): (String, String) = body.deserialize().unwrap();
            let value = shared
                .state()
                .objects
                .get(&path)
                .and_then(|object| object.get(&interface))
                .and_then(|properties| properties.get(&name))
                .map(|value| value.try_clone().unwrap());
            match value {
                Some(value) => connection.reply(&header, &(value,)).unwrap(),
                None => fail("org.freedesktop.DBus.Error.UnknownProperty"),
            }
        }
        (SIM, "SendPin") => {
            let (pin,): (String,) = body.deserialize().unwrap();
            record(shared, format!("SendPin {path} {pin}"));
            match failure {
                Some(error) => fail(&error),
                None => {
                    // The right PIN is 1234: the lock is gone and the modem registers.
                    if pin == "1234" {
                        set_and_announce(shared, MODEM0, MODEM, "UnlockRequired", ov(1u32));
                        set_and_announce(shared, MODEM0, MODEM, "State", ov(8i32));
                        connection.reply(&header, &()).unwrap();
                    } else {
                        fail(
                            "org.freedesktop.ModemManager1.Error.MobileEquipment.IncorrectPassword",
                        );
                    }
                }
            }
        }
        (SIM, "SendPuk") => {
            let (puk, pin): (String, String) = body.deserialize().unwrap();
            record(shared, format!("SendPuk {path} {puk} {pin}"));
            match failure {
                Some(error) => fail(&error),
                None => connection.reply(&header, &()).unwrap(),
            }
        }
        (MODEM, "SetCurrentModes") => {
            let ((allowed, preferred),): ((u32, u32),) = body.deserialize().unwrap();
            record(
                shared,
                format!("SetCurrentModes {path} {allowed} {preferred}"),
            );
            match failure {
                Some(error) => fail(&error),
                None => {
                    set_and_announce(
                        shared,
                        &path,
                        MODEM,
                        "CurrentModes",
                        ov((allowed, preferred)),
                    );
                    connection.reply(&header, &()).unwrap();
                }
            }
        }
        (MODEM_3GPP, "Scan") => {
            record(shared, format!("Scan {path}"));
            match failure {
                Some(error) => fail(&error),
                None => {
                    let results: Vec<HashMap<String, OwnedValue>> = shared
                        .state()
                        .scan
                        .iter()
                        .map(|(status, long, short, code, access)| {
                            HashMap::from([
                                ("status".to_owned(), ov(*status)),
                                ("operator-long".to_owned(), ov(long.clone())),
                                ("operator-short".to_owned(), ov(short.clone())),
                                ("operator-code".to_owned(), ov(code.clone())),
                                ("access-technology".to_owned(), ov(*access)),
                            ])
                        })
                        .collect();
                    connection.reply(&header, &(results,)).unwrap();
                }
            }
        }
        (MODEM_3GPP, "Register") => {
            let (code,): (String,) = body.deserialize().unwrap();
            record(shared, format!("Register {path} {code}"));
            match failure {
                Some(error) => fail(&error),
                None => connection.reply(&header, &()).unwrap(),
            }
        }
        _ => fail("org.freedesktop.DBus.Error.UnknownMethod"),
    }
}

use super::fake_nm::{self as nm, FakeNm};

pub fn gsm_profile(apn: &str) -> nm::SettingsMap {
    nm::settings(vec![
        (
            "connection",
            vec![
                ("id", nm::s("Example")),
                ("uuid", nm::s(&nm::uuid(80))),
                ("type", nm::s("gsm")),
                ("autoconnect", nm::v(false)),
            ],
        ),
        ("gsm", vec![("apn", nm::s(apn)), ("home-only", nm::v(true))]),
    ])
}

/// A modem device `cdc-wdm0` in the fake NetworkManager, with the `gsm` profile 8 when asked (its APN is `internet`).
pub fn add_modem_device(nm_fake: &FakeNm, with_profile: bool) {
    let profiles = if with_profile {
        nm_fake.add_profile(8, gsm_profile("internet"));
        vec![nm::profile(8)]
    } else {
        Vec::new()
    };
    nm_fake.add_object(
        &nm::device(3),
        BTreeMap::from([(
            nm::DEVICE.to_owned(),
            nm::props(vec![
                ("Interface", nm::s("cdc-wdm0")),
                ("IpInterface", nm::s("wwan0")),
                ("Driver", nm::s("qmi_wwan")),
                ("DeviceType", nm::v(8u32)),
                ("State", nm::v(30u32)),
                ("StateReason", nm::v((0u32, 0u32))),
                ("ActiveConnection", nm::op("/")),
                ("Ip4Config", nm::op("/")),
                ("Managed", nm::v(true)),
                ("Autoconnect", nm::v(true)),
                ("Real", nm::v(true)),
                ("AvailableConnections", nm::ao(&profiles)),
                ("HwAddress", nm::s("")),
            ]),
        )]),
    );
    nm_fake.set_property(
        nm::NM,
        nm::MANAGER,
        "Devices",
        nm::ao(&[nm::device(1), nm::device(2), nm::device(3)]),
    );
}
