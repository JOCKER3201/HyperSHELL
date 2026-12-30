// Ported from HyperTK (Apache-2.0):
//   crates/svc-bluetooth/tests/support/fake_bluez.rs (the raw message handler, the object store, the recorded calls)
// See LICENSES/Apache-2.0.txt.
//
// A fake system service on the shell's private system bus (tests/common's `system_bus_address`; the real
// NetworkManager, bluetoothd and the machine's network and Bluetooth are never touched): either NetworkManager or
// bluetoothd, with the objects the network tiles read.
//
// Written from NetworkManager's D-Bus interface descriptions (`/usr/share/dbus-1/interfaces/
// org.freedesktop.NetworkManager*.xml`: property names and types, method signatures; `nm-settings-dbus(5)` for the
// profile's settings; the enum values its API reference gives: `NMDeviceType` 2 Wi-Fi, `NMDeviceState` 100 activated,
// `NMActiveConnectionState` 2 activated, `NM80211Mode` 2 infrastructure, `NMState` 70 connected), BlueZ 5.88's
// `doc/org.bluez.Adapter.rst`, `Device.rst` and `AgentManager.rst`, and the D-Bus Specification (`ObjectManager`,
// `Properties`), as HyperTK's fakes are. No code of NetworkManager or BlueZ is read.
//
// PORT: one store and handler for both services (`Kind`); the connection is made from the rig's
// `DBUS_SESSION_BUS_ADDRESS` instead of a `PrivateBus`; the name is released when the fake is dropped.
//
// Owner: p2-tiles-network.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};

use hypertk_dbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};
use zbus::message::Type as MessageType;

pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
pub const OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";

pub const NM: &str = "org.freedesktop.NetworkManager";
pub const NM_PATH: &str = "/org/freedesktop/NetworkManager";
pub const NM_DEVICE: &str = "org.freedesktop.NetworkManager.Device";
pub const NM_WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
pub const NM_AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
pub const NM_ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
pub const NM_SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
pub const NM_CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";
pub const WLAN0: &str = "/org/freedesktop/NetworkManager/Devices/2";
pub const AP_HOME: &str = "/org/freedesktop/NetworkManager/AccessPoint/1";
pub const AP_CAFE: &str = "/org/freedesktop/NetworkManager/AccessPoint/2";
pub const ACTIVE_HOME: &str = "/org/freedesktop/NetworkManager/ActiveConnection/1";
pub const SETTINGS: &str = "/org/freedesktop/NetworkManager/Settings";
pub const PROFILE_HOME: &str = "/org/freedesktop/NetworkManager/Settings/1";
pub const HOME_UUID: &str = "6d1f3f5a-2222-4333-8444-000000000001";

pub const BLUEZ: &str = "org.bluez";
pub const ADAPTER: &str = "org.bluez.Adapter1";
pub const DEVICE: &str = "org.bluez.Device1";
pub const HCI0: &str = "/org/bluez/hci0";
pub const HEADPHONES: &str = "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_01";

pub type Properties = BTreeMap<String, OwnedValue>;
pub type Interfaces = BTreeMap<String, Properties>;

/// One property value.
pub fn ov<'a>(value: impl Into<Value<'a>>) -> OwnedValue {
    value
        .into()
        .try_into()
        .expect("a value without file descriptors")
}

pub fn object_path(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

fn paths(list: &[&str]) -> OwnedValue {
    ov(list
        .iter()
        .map(|path| object_path(path))
        .collect::<Vec<_>>())
}

fn props(pairs: Vec<(&str, OwnedValue)>) -> Properties {
    pairs
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}

/// Which service the fake is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    NetworkManager,
    Bluez,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::NetworkManager => NM,
            Kind::Bluez => BLUEZ,
        }
    }

    /// Where the service's `ObjectManager` is.
    fn manager_path(self) -> &'static str {
        match self {
            Kind::NetworkManager => "/org/freedesktop",
            Kind::Bluez => "/",
        }
    }
}

/// NetworkManager with Wi-Fi on, the device `wlan0` connected to "Home" (WPA2) and seeing "Cafe" (open), and the saved
/// profile "Home".
pub fn network_manager() -> BTreeMap<String, Interfaces> {
    let mut objects = BTreeMap::new();
    objects.insert(
        NM_PATH.to_owned(),
        BTreeMap::from([(
            NM.to_owned(),
            props(vec![
                ("Devices", paths(&[WLAN0])),
                ("AllDevices", paths(&[WLAN0])),
                ("Checkpoints", paths(&[])),
                ("NetworkingEnabled", ov(true)),
                ("WirelessEnabled", ov(true)),
                ("WirelessHardwareEnabled", ov(true)),
                ("WwanEnabled", ov(false)),
                ("WwanHardwareEnabled", ov(false)),
                ("ActiveConnections", paths(&[ACTIVE_HOME])),
                ("PrimaryConnection", ov(object_path(ACTIVE_HOME))),
                ("PrimaryConnectionType", ov("802-11-wireless")),
                ("ActivatingConnection", ov(object_path("/"))),
                ("Startup", ov(false)),
                ("Version", ov("1.54.0")),
                ("State", ov(70u32)),
                ("Connectivity", ov(4u32)),
                ("Metered", ov(0u32)),
            ]),
        )]),
    );
    objects.insert(
        WLAN0.to_owned(),
        BTreeMap::from([
            (
                NM_DEVICE.to_owned(),
                props(vec![
                    ("Udi", ov("/sys/devices/virtual/net/wlan0")),
                    ("Path", ov("")),
                    ("Interface", ov("wlan0")),
                    ("IpInterface", ov("wlan0")),
                    ("Driver", ov("fake")),
                    ("Capabilities", ov(1u32)),
                    ("State", ov(100u32)),
                    ("StateReason", ov((100u32, 0u32))),
                    ("ActiveConnection", ov(object_path(ACTIVE_HOME))),
                    ("Ip4Config", ov(object_path("/"))),
                    ("Ip6Config", ov(object_path("/"))),
                    ("Managed", ov(true)),
                    ("Autoconnect", ov(true)),
                    ("DeviceType", ov(2u32)),
                    ("AvailableConnections", paths(&[PROFILE_HOME])),
                    ("HwAddress", ov("02:00:00:00:00:02")),
                    ("Mtu", ov(1500u32)),
                    ("Metered", ov(0u32)),
                    ("Real", ov(true)),
                ]),
            ),
            (
                NM_WIRELESS.to_owned(),
                props(vec![
                    ("HwAddress", ov("02:00:00:00:00:02")),
                    ("PermHwAddress", ov("02:00:00:00:00:02")),
                    ("Mode", ov(2u32)),
                    ("Bitrate", ov(0u32)),
                    ("AccessPoints", paths(&[AP_HOME, AP_CAFE])),
                    ("ActiveAccessPoint", ov(object_path(AP_HOME))),
                    ("WirelessCapabilities", ov(0x7ffu32)),
                    ("LastScan", ov(-1i64)),
                ]),
            ),
        ]),
    );
    let access_point = |ssid: &str, strength: u8, flags: u32, rsn: u32, address: &str| {
        BTreeMap::from([(
            NM_AP.to_owned(),
            props(vec![
                ("Flags", ov(flags)),
                ("WpaFlags", ov(0u32)),
                ("RsnFlags", ov(rsn)),
                ("Ssid", ov(ssid.as_bytes().to_vec())),
                ("Frequency", ov(2412u32)),
                ("HwAddress", ov(address)),
                ("Mode", ov(2u32)),
                ("MaxBitrate", ov(0u32)),
                ("Bandwidth", ov(20u32)),
                ("Strength", ov(strength)),
                ("LastSeen", ov(0i32)),
            ]),
        )])
    };
    // RsnFlags 0x188: PAIR_CCMP, GROUP_CCMP, KEY_MGMT_PSK (WPA2 personal).
    objects.insert(
        AP_HOME.to_owned(),
        access_point("Home", 80, 1, 0x188, "00:11:22:33:44:01"),
    );
    objects.insert(
        AP_CAFE.to_owned(),
        access_point("Cafe", 60, 0, 0, "00:11:22:33:44:02"),
    );
    objects.insert(
        ACTIVE_HOME.to_owned(),
        BTreeMap::from([(
            NM_ACTIVE.to_owned(),
            props(vec![
                ("Connection", ov(object_path(PROFILE_HOME))),
                ("SpecificObject", ov(object_path(AP_HOME))),
                ("Id", ov("Home")),
                ("Uuid", ov(HOME_UUID)),
                ("Type", ov("802-11-wireless")),
                ("Devices", paths(&[WLAN0])),
                ("State", ov(2u32)),
                ("StateFlags", ov(0u32)),
                ("Default", ov(true)),
                ("Ip4Config", ov(object_path("/"))),
                ("Dhcp4Config", ov(object_path("/"))),
                ("Default6", ov(false)),
                ("Ip6Config", ov(object_path("/"))),
                ("Dhcp6Config", ov(object_path("/"))),
                ("Vpn", ov(false)),
                ("Controller", ov(object_path("/"))),
                ("Master", ov(object_path("/"))),
            ]),
        )]),
    );
    objects.insert(
        SETTINGS.to_owned(),
        BTreeMap::from([(
            NM_SETTINGS.to_owned(),
            props(vec![
                ("Connections", paths(&[PROFILE_HOME])),
                ("Hostname", ov("rig")),
                ("CanModify", ov(true)),
                ("VersionId", ov(1u64)),
            ]),
        )]),
    );
    objects.insert(
        PROFILE_HOME.to_owned(),
        BTreeMap::from([(
            NM_CONNECTION.to_owned(),
            props(vec![
                ("Unsaved", ov(false)),
                ("Flags", ov(0u32)),
                ("Filename", ov("")),
            ]),
        )]),
    );
    objects
}

/// The settings of the profile "Home" (`GetSettings`, `a{sa{sv}}`, keys of `nm-settings-dbus(5)`).
fn home_settings() -> HashMap<String, HashMap<String, OwnedValue>> {
    HashMap::from([
        (
            "connection".to_owned(),
            HashMap::from([
                ("id".to_owned(), ov("Home")),
                ("uuid".to_owned(), ov(HOME_UUID)),
                ("type".to_owned(), ov("802-11-wireless")),
                ("timestamp".to_owned(), ov(1_700_000_000u64)),
            ]),
        ),
        (
            "802-11-wireless".to_owned(),
            HashMap::from([
                ("ssid".to_owned(), ov(b"Home".to_vec())),
                ("mode".to_owned(), ov("infrastructure")),
            ]),
        ),
        (
            "802-11-wireless-security".to_owned(),
            HashMap::from([("key-mgmt".to_owned(), ov("wpa-psk"))]),
        ),
    ])
}

/// bluetoothd with the adapter `hci0` on and the headphones "Rig Headphones" connected.
pub fn bluez() -> BTreeMap<String, Interfaces> {
    let mut objects = BTreeMap::new();
    objects.insert(
        HCI0.to_owned(),
        BTreeMap::from([(
            ADAPTER.to_owned(),
            props(vec![
                ("Address", ov("00:1A:7D:DA:71:13")),
                ("AddressType", ov("public")),
                ("Name", ov("rig")),
                ("Alias", ov("rig")),
                ("Class", ov(0x6c010cu32)),
                ("Powered", ov(true)),
                ("PowerState", ov("on")),
                ("Discoverable", ov(false)),
                ("DiscoverableTimeout", ov(180u32)),
                ("Pairable", ov(true)),
                ("PairableTimeout", ov(0u32)),
                ("Discovering", ov(false)),
            ]),
        )]),
    );
    objects.insert(
        HEADPHONES.to_owned(),
        BTreeMap::from([(
            DEVICE.to_owned(),
            props(vec![
                ("Address", ov("AA:BB:CC:DD:EE:01")),
                ("AddressType", ov("public")),
                ("Name", ov("Rig Headphones")),
                ("Alias", ov("Rig Headphones")),
                ("Icon", ov("audio-headset")),
                ("Class", ov(0x240404u32)),
                ("Paired", ov(true)),
                ("Bonded", ov(true)),
                ("Trusted", ov(true)),
                ("Blocked", ov(false)),
                ("Connected", ov(true)),
                ("LegacyPairing", ov(false)),
                ("Adapter", ov(object_path(HCI0))),
            ]),
        )]),
    );
    objects
}

struct State {
    objects: BTreeMap<String, Interfaces>,
    calls: Vec<String>,
}

struct Shared {
    kind: Kind,
    connection: zbus::blocking::Connection,
    state: Mutex<State>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A fake service owning its name on the shell's system bus.
pub struct FakeService {
    shared: Arc<Shared>,
    /// The test's private system bus ([`crate::common::system_bus`]), held while the fake lives.
    _bus: Arc<hypertk_dbus::testing::PrivateBus>,
}

impl FakeService {
    /// Owns the service's name on the shell's system bus ([`crate::common::system_bus_address`]) with these objects;
    /// may start before the shell.
    pub fn start(kind: Kind, objects: BTreeMap<String, Interfaces>) -> FakeService {
        let bus = crate::common::system_bus();
        let connection = zbus::blocking::connection::Builder::address(bus.address())
            .expect("the system bus's address")
            .build()
            .expect("connect the fake service");
        let shared = Arc::new(Shared {
            kind,
            connection: connection.clone(),
            state: Mutex::new(State {
                objects,
                calls: Vec::new(),
            }),
        });
        connection
            .request_name(kind.name())
            .expect("own the service's name");
        let worker = shared.clone();
        let messages = zbus::blocking::MessageIterator::from(&connection);
        std::thread::spawn(move || {
            for message in messages {
                let Ok(message) = message else { break };
                if message.message_type() == MessageType::MethodCall {
                    handle(&worker, message);
                }
            }
        });
        FakeService { shared, _bus: bus }
    }

    /// The calls so far (`Member path args`), in order.
    pub fn calls(&self) -> Vec<String> {
        self.shared.state().calls.clone()
    }

    /// Whether a call with exactly this text came.
    pub fn has_call(&self, text: &str) -> bool {
        self.calls().iter().any(|call| call == text)
    }

    /// Changes a property and announces it (`PropertiesChanged`).
    pub fn set_property(&self, path: &str, interface: &str, name: &str, value: OwnedValue) {
        set_and_announce(&self.shared, path, interface, name, value);
    }
}

impl Drop for FakeService {
    fn drop(&mut self) {
        let _ = self.shared.connection.release_name(self.shared.kind.name());
    }
}

fn set_and_announce(shared: &Shared, path: &str, interface: &str, name: &str, value: OwnedValue) {
    {
        let mut state = shared.state();
        let properties = state
            .objects
            .entry(path.to_owned())
            .or_default()
            .entry(interface.to_owned())
            .or_default();
        properties.insert(name.to_owned(), value.try_clone().unwrap());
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
    shared.state().calls.push(text);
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
    let unknown = |name: &str| {
        connection
            .reply_error(&header, name.to_owned(), &"not in the fake")
            .unwrap();
    };

    match (interface.as_str(), member.as_str()) {
        (OBJECT_MANAGER, "GetManagedObjects") if path == shared.kind.manager_path() => {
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
                None => unknown("org.freedesktop.DBus.Error.UnknownProperty"),
            }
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
        (PROPERTIES, "Set") => {
            let (interface, name, value): (String, String, OwnedValue) =
                body.deserialize().unwrap();
            record(
                shared,
                format!("Set {path} {interface} {name} {:?}", *value),
            );
            set_and_announce(shared, &path, &interface, &name, value);
            connection.reply(&header, &()).unwrap();
        }
        // NetworkManager.
        (NM_CONNECTION, "GetSettings") if path == PROFILE_HOME => {
            record(shared, format!("GetSettings {path}"));
            connection.reply(&header, &home_settings()).unwrap();
        }
        (NM_CONNECTION, "GetSecrets") => {
            record(shared, format!("GetSecrets {path}"));
            connection
                .reply(
                    &header,
                    &HashMap::<String, HashMap<String, OwnedValue>>::new(),
                )
                .unwrap();
        }
        (NM, "ActivateConnection") => {
            let (profile, device, specific): (OwnedObjectPath, OwnedObjectPath, OwnedObjectPath) =
                body.deserialize().unwrap();
            record(
                shared,
                format!("ActivateConnection {profile} {device} {specific}"),
            );
            connection
                .reply(&header, &(object_path(ACTIVE_HOME),))
                .unwrap();
        }
        (NM, "DeactivateConnection") => {
            let (active,): (OwnedObjectPath,) = body.deserialize().unwrap();
            record(shared, format!("DeactivateConnection {active}"));
            connection.reply(&header, &()).unwrap();
        }
        (NM_WIRELESS, "RequestScan") => {
            record(shared, format!("RequestScan {path}"));
            connection.reply(&header, &()).unwrap();
        }
        (
            "org.freedesktop.NetworkManager.AgentManager",
            "Register" | "RegisterWithCapabilities" | "Unregister",
        ) => {
            record(shared, format!("{member} {path}"));
            connection.reply(&header, &()).unwrap();
        }
        // bluetoothd.
        (ADAPTER, "StartDiscovery" | "StopDiscovery") => {
            record(shared, format!("{member} {path}"));
            set_and_announce(
                shared,
                &path,
                ADAPTER,
                "Discovering",
                ov(member == "StartDiscovery"),
            );
            connection.reply(&header, &()).unwrap();
        }
        (DEVICE, "Connect" | "Disconnect") => {
            record(shared, format!("{member} {path}"));
            set_and_announce(shared, &path, DEVICE, "Connected", ov(member == "Connect"));
            connection.reply(&header, &()).unwrap();
        }
        (
            "org.bluez.AgentManager1",
            "RegisterAgent" | "RequestDefaultAgent" | "UnregisterAgent",
        ) => {
            record(shared, format!("{member} {path}"));
            connection.reply(&header, &()).unwrap();
        }
        _ => unknown("org.freedesktop.DBus.Error.UnknownMethod"),
    }
}

/// An object path as a value (for `set_property`).
pub fn path_value(path: &str) -> OwnedValue {
    ov(ObjectPath::try_from(path).unwrap())
}
