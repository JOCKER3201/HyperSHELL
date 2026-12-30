// hyper-shell, no QML counterpart: a ModemManager client for the Mobile Network page (docs/SETTINGS.md section 5.9): the
// modems it manages with their state, signal, operator, registration, SIM, numbers and network modes, read through
// hypertk-dbus's `ObjectManager` (which keeps the objects and their properties current), and the few calls the page
// makes (unlocking the SIM, the allowed network modes, choosing an operator). The data connection itself is
// NetworkManager's (`network.rs`): it drives ModemManager for the connection and owns the `gsm` profiles, as GNOME's
// panel does.
//
// Written from ModemManager's D-Bus interface descriptions (`org.freedesktop.ModemManager1.Modem`, `.Modem3gpp`, `.Sim`
// in the system's dbus-1 interface directory: property names, types, method signatures) and its API reference for the
// numbers of the enumerations (`MMModemState`, `MMModem3gppRegistrationState`, `MMModemLock`, `MMModemAccessTechnology`,
// `MMModemMode`). No ModemManager code is used.
//
// Owner: settings-connectivity.

use hypertk_dbus::zvariant::OwnedValue;
use hypertk_dbus::{Bus, Error, ObjectManager, Secret};

/// ModemManager's bus name.
pub const MM_NAME: &str = "org.freedesktop.ModemManager1";
/// Its object manager.
pub const MM_PATH: &str = "/org/freedesktop/ModemManager1";
/// `org.freedesktop.ModemManager1.Modem`.
pub const MODEM: &str = "org.freedesktop.ModemManager1.Modem";
/// `org.freedesktop.ModemManager1.Modem.Modem3gpp`.
pub const MODEM_3GPP: &str = "org.freedesktop.ModemManager1.Modem.Modem3gpp";
/// `org.freedesktop.ModemManager1.Sim`.
pub const SIM: &str = "org.freedesktop.ModemManager1.Sim";

/// `MMModemState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ModemState {
    /// -1: the modem is unusable.
    Failed,
    /// 0.
    #[default]
    Unknown,
    /// 1.
    Initializing,
    /// 2: the SIM needs a code.
    Locked,
    /// 3: the modem is off (its radio is).
    Disabled,
    /// 4.
    Disabling,
    /// 5.
    Enabling,
    /// 6: on, not registered.
    Enabled,
    /// 7.
    Searching,
    /// 8: registered with a network.
    Registered,
    /// 9.
    Disconnecting,
    /// 10.
    Connecting,
    /// 11: a data connection is up.
    Connected,
}

impl ModemState {
    /// From the D-Bus value.
    pub fn from_i32(value: i32) -> ModemState {
        match value {
            -1 => ModemState::Failed,
            1 => ModemState::Initializing,
            2 => ModemState::Locked,
            3 => ModemState::Disabled,
            4 => ModemState::Disabling,
            5 => ModemState::Enabling,
            6 => ModemState::Enabled,
            7 => ModemState::Searching,
            8 => ModemState::Registered,
            9 => ModemState::Disconnecting,
            10 => ModemState::Connecting,
            11 => ModemState::Connected,
            _ => ModemState::Unknown,
        }
    }

    /// The state in words.
    pub fn text(self) -> &'static str {
        match self {
            ModemState::Failed => "Failed",
            ModemState::Unknown => "Unknown",
            ModemState::Initializing => "Starting",
            ModemState::Locked => "Locked",
            ModemState::Disabled => "Off",
            ModemState::Disabling => "Turning off",
            ModemState::Enabling => "Turning on",
            ModemState::Enabled => "Not registered",
            ModemState::Searching => "Searching for a network",
            ModemState::Registered => "Registered",
            ModemState::Disconnecting => "Disconnecting",
            ModemState::Connecting => "Connecting",
            ModemState::Connected => "Connected",
        }
    }
}

/// `MMModem3gppRegistrationState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Registration {
    /// 0.
    #[default]
    Idle,
    /// 1.
    Home,
    /// 2.
    Searching,
    /// 3.
    Denied,
    /// 4.
    Unknown,
    /// 5.
    Roaming,
    /// 6.
    HomeSmsOnly,
    /// 7.
    RoamingSmsOnly,
    /// 8.
    EmergencyOnly,
    /// 9.
    HomeCsfbNotPreferred,
    /// 10.
    RoamingCsfbNotPreferred,
    /// 11.
    AttachedRlos,
}

impl Registration {
    /// From the D-Bus value.
    pub fn from_u32(value: u32) -> Registration {
        match value {
            1 => Registration::Home,
            2 => Registration::Searching,
            3 => Registration::Denied,
            4 => Registration::Unknown,
            5 => Registration::Roaming,
            6 => Registration::HomeSmsOnly,
            7 => Registration::RoamingSmsOnly,
            8 => Registration::EmergencyOnly,
            9 => Registration::HomeCsfbNotPreferred,
            10 => Registration::RoamingCsfbNotPreferred,
            11 => Registration::AttachedRlos,
            _ => Registration::Idle,
        }
    }

    /// Whether the modem is registered with a network other than its home one.
    pub fn is_roaming(self) -> bool {
        matches!(
            self,
            Registration::Roaming
                | Registration::RoamingSmsOnly
                | Registration::RoamingCsfbNotPreferred
        )
    }

    /// Whether the modem is registered at all (home or roaming).
    pub fn is_registered(self) -> bool {
        self.is_roaming()
            || matches!(
                self,
                Registration::Home
                    | Registration::HomeSmsOnly
                    | Registration::HomeCsfbNotPreferred
                    | Registration::AttachedRlos
            )
    }

    /// The state in words.
    pub fn text(self) -> &'static str {
        match self {
            Registration::Idle => "Not registered",
            Registration::Home => "Home network",
            Registration::Searching => "Searching",
            Registration::Denied => "Registration denied",
            Registration::Unknown => "Unknown",
            Registration::Roaming => "Roaming",
            Registration::HomeSmsOnly => "Home network (text messages only)",
            Registration::RoamingSmsOnly => "Roaming (text messages only)",
            Registration::EmergencyOnly => "Emergency calls only",
            Registration::HomeCsfbNotPreferred => "Home network (voice over 2G or 3G)",
            Registration::RoamingCsfbNotPreferred => "Roaming (voice over 2G or 3G)",
            Registration::AttachedRlos => "Registered (limited service)",
        }
    }
}

/// `MMModemLock`: what the SIM or the modem waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lock {
    /// 0.
    #[default]
    Unknown,
    /// 1: nothing.
    None,
    /// 2.
    SimPin,
    /// 3.
    SimPin2,
    /// 4.
    SimPuk,
    /// 5.
    SimPuk2,
    /// Any other (network, corporate and service-provider locks: 6 and up).
    Other(u32),
}

impl Lock {
    /// From the D-Bus value.
    pub fn from_u32(value: u32) -> Lock {
        match value {
            0 => Lock::Unknown,
            1 => Lock::None,
            2 => Lock::SimPin,
            3 => Lock::SimPin2,
            4 => Lock::SimPuk,
            5 => Lock::SimPuk2,
            other => Lock::Other(other),
        }
    }

    /// The value `UnlockRetries` is keyed by (the same numbers).
    pub fn value(self) -> u32 {
        match self {
            Lock::Unknown => 0,
            Lock::None => 1,
            Lock::SimPin => 2,
            Lock::SimPin2 => 3,
            Lock::SimPuk => 4,
            Lock::SimPuk2 => 5,
            Lock::Other(value) => value,
        }
    }

    /// Whether the user can unlock it here: a PIN or a PUK.
    pub fn is_unlockable(self) -> bool {
        matches!(self, Lock::SimPin | Lock::SimPuk)
    }
}

/// The access technology of a `AccessTechnologies` bit mask: the best one it holds (5G NR, then LTE, then the 3G and 2G
/// families), as a phone's status bar names it.
pub fn access_text(bits: u32) -> &'static str {
    // MMModemAccessTechnology: POTS 1, GSM 2, GSM compact 4, GPRS 8, EDGE 16, UMTS 32, HSDPA 64, HSUPA 128, HSPA 256,
    // HSPA+ 512, 1xRTT 1024, EVDO0 2048, EVDOA 4096, EVDOB 8192, LTE 16384, 5GNR 32768, LTE Cat-M 65536, NB-IoT 131072.
    const LTE: u32 = 1 << 14;
    const NR: u32 = 1 << 15;
    const LTE_M: u32 = 1 << 16;
    const NB_IOT: u32 = 1 << 17;
    const THREE_G: u32 = (1 << 5) | (1 << 6) | (1 << 7) | (1 << 8) | (1 << 9);
    const CDMA: u32 = (1 << 10) | (1 << 11) | (1 << 12) | (1 << 13);
    const TWO_G: u32 = (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4);
    if bits & NR != 0 {
        "5G"
    } else if bits & LTE != 0 {
        "4G (LTE)"
    } else if bits & LTE_M != 0 {
        "LTE-M"
    } else if bits & NB_IOT != 0 {
        "NB-IoT"
    } else if bits & THREE_G != 0 {
        "3G"
    } else if bits & CDMA != 0 {
        "CDMA"
    } else if bits & TWO_G != 0 {
        "2G"
    } else {
        ""
    }
}

/// `MMModemMode`: 2G (2), 3G (4), 4G (8) and 5G (16); bit 1 is circuit-switched voice only; all bits is "any".
pub const MODE_2G: u32 = 1 << 1;
/// 3G.
pub const MODE_3G: u32 = 1 << 2;
/// 4G.
pub const MODE_4G: u32 = 1 << 3;
/// 5G.
pub const MODE_5G: u32 = 1 << 4;
/// Any mode (`MM_MODEM_MODE_ANY`).
pub const MODE_ANY: u32 = u32::MAX;

/// The generations of a mode mask, lowest first ("2G", "3G"...).
fn generations(mask: u32) -> Vec<&'static str> {
    [
        (MODE_2G, "2G"),
        (MODE_3G, "3G"),
        (MODE_4G, "4G"),
        (MODE_5G, "5G"),
    ]
    .into_iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, name)| name)
    .collect()
}

/// A pair of allowed modes and preferred mode in words: "2G, 3G and 4G, 4G preferred", "4G only", "Any".
pub fn modes_text(allowed: u32, preferred: u32) -> String {
    if allowed == MODE_ANY {
        return "Any".to_owned();
    }
    let allowed_names = generations(allowed);
    let list = match allowed_names.as_slice() {
        [] => return "Voice only".to_owned(),
        [only] => return format!("{only} only"),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    };
    match generations(preferred).as_slice() {
        [one] => format!("{list}, {one} preferred"),
        _ => list,
    }
}

/// What the SIM card says.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SimInfo {
    /// The SIM object's path.
    pub path: String,
    /// `OperatorName`: the operator the SIM belongs to.
    pub operator: String,
}

/// One modem, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ModemInfo {
    /// The object path (`/org/freedesktop/ModemManager1/Modem/0`).
    pub path: String,
    /// `Manufacturer`.
    pub manufacturer: String,
    /// `Model`.
    pub model: String,
    /// `Revision`: the firmware.
    pub revision: String,
    /// `Modem3gpp.Imei`, else `EquipmentIdentifier`.
    pub imei: String,
    /// `PrimaryPort`: the port NetworkManager names the device by.
    pub primary_port: String,
    /// The names of every port.
    pub ports: Vec<String>,
    /// `State`.
    pub state: ModemState,
    /// `UnlockRequired`.
    pub lock: Lock,
    /// The attempts left for the lock (`UnlockRetries`), when known.
    pub retries: Option<u32>,
    /// `SignalQuality`: per cent, 0 to 100.
    pub signal: u32,
    /// `AccessTechnologies`.
    pub access: u32,
    /// `Modem3gpp.OperatorName`.
    pub operator: String,
    /// `Modem3gpp.OperatorCode` (MCC and MNC).
    pub operator_code: String,
    /// `Modem3gpp.RegistrationState`.
    pub registration: Registration,
    /// `OwnNumbers`.
    pub numbers: Vec<String>,
    /// The SIM, when there is one.
    pub sim: Option<SimInfo>,
    /// `SupportedModes`: (allowed, preferred) pairs.
    pub supported_modes: Vec<(u32, u32)>,
    /// `CurrentModes`.
    pub current_modes: (u32, u32),
}

impl ModemInfo {
    /// The name the page shows: manufacturer and model, else the model, else "Modem".
    pub fn name(&self) -> String {
        let name = format!("{} {}", self.manufacturer.trim(), self.model.trim());
        let name = name.trim();
        if name.is_empty() {
            "Mobile broadband modem".to_owned()
        } else {
            name.to_owned()
        }
    }

    /// The SIM's state in words: "No SIM card", "Ready", "PIN needed (3 attempts left)".
    pub fn sim_text(&self) -> String {
        let attempts = |retries: Option<u32>| match retries {
            Some(1) => " (1 attempt left)".to_owned(),
            Some(count) => format!(" ({count} attempts left)"),
            None => String::new(),
        };
        match (&self.sim, self.lock) {
            (None, Lock::SimPin | Lock::SimPuk | Lock::None | Lock::Unknown) => {
                "No SIM card".to_owned()
            }
            (Some(_), Lock::SimPin) => format!("PIN needed{}", attempts(self.retries)),
            (Some(_), Lock::SimPuk) => format!("PUK needed{}", attempts(self.retries)),
            (Some(_), Lock::SimPin2 | Lock::SimPuk2) => "Locked (second code)".to_owned(),
            (Some(_), Lock::Other(_)) => "Locked by the operator".to_owned(),
            (Some(sim), _) if !sim.operator.is_empty() => format!("Ready • {}", sim.operator),
            (Some(_), _) => "Ready".to_owned(),
            (None, _) => "No SIM card".to_owned(),
        }
    }

    /// The modes the modem is set to, in words.
    pub fn modes_text(&self) -> String {
        modes_text(self.current_modes.0, self.current_modes.1)
    }

    /// The network line: the operator, the access technology and how it is registered.
    pub fn network_text(&self) -> String {
        let mut parts = Vec::new();
        if !self.operator.is_empty() {
            parts.push(self.operator.clone());
        }
        let access = access_text(self.access);
        if !access.is_empty() && self.registration.is_registered() {
            parts.push(access.to_owned());
        }
        parts.push(self.registration.text().to_owned());
        parts.join(" • ")
    }
}

// ---- reading ------------------------------------------------------------------------------------------------------

fn text(manager: &ObjectManager, path: &str, interface: &str, name: &str) -> String {
    manager
        .property_as::<String>(path, interface, name)
        .unwrap_or_default()
}

/// Every modem the manager lists, in path order.
pub fn read_modems(manager: &ObjectManager) -> Vec<ModemInfo> {
    manager
        .objects_with(MODEM)
        .into_iter()
        .map(|path| read_modem(manager, &path))
        .collect()
}

fn read_modem(manager: &ObjectManager, path: &str) -> ModemInfo {
    let get = |name: &str| text(manager, path, MODEM, name);
    let three_gpp = |name: &str| text(manager, path, MODEM_3GPP, name);
    let lock = Lock::from_u32(
        manager
            .property_as::<u32>(path, MODEM, "UnlockRequired")
            .unwrap_or(0),
    );
    let retries = manager
        .property(path, MODEM, "UnlockRetries")
        .and_then(|value| std::collections::HashMap::<u32, u32>::try_from(value).ok())
        .and_then(|retries| retries.get(&lock.value()).copied());
    let (signal, _recent) = manager
        .property_as::<(u32, bool)>(path, MODEM, "SignalQuality")
        .unwrap_or((0, false));
    let ports: Vec<(String, u32)> = manager
        .property_as::<Vec<(String, u32)>>(path, MODEM, "Ports")
        .unwrap_or_default();
    let imei = {
        let imei = three_gpp("Imei");
        if imei.is_empty() {
            get("EquipmentIdentifier")
        } else {
            imei
        }
    };
    let sim = manager
        .property_as::<hypertk_dbus::zvariant::OwnedObjectPath>(path, MODEM, "Sim")
        .map(|sim| sim.as_str().to_owned())
        .filter(|sim| sim != "/")
        .map(|sim| SimInfo {
            operator: text(manager, &sim, SIM, "OperatorName"),
            path: sim,
        });
    ModemInfo {
        path: path.to_owned(),
        manufacturer: get("Manufacturer"),
        model: get("Model"),
        revision: get("Revision"),
        imei,
        primary_port: get("PrimaryPort"),
        ports: ports.into_iter().map(|(name, _)| name).collect(),
        state: ModemState::from_i32(
            manager
                .property_as::<i32>(path, MODEM, "State")
                .unwrap_or(0),
        ),
        lock,
        retries,
        signal: signal.min(100),
        access: manager
            .property_as::<u32>(path, MODEM, "AccessTechnologies")
            .unwrap_or(0),
        operator: three_gpp("OperatorName"),
        operator_code: three_gpp("OperatorCode"),
        registration: Registration::from_u32(
            manager
                .property_as::<u32>(path, MODEM_3GPP, "RegistrationState")
                .unwrap_or(0),
        ),
        numbers: manager
            .property_as::<Vec<String>>(path, MODEM, "OwnNumbers")
            .unwrap_or_default()
            .into_iter()
            .filter(|number| !number.is_empty())
            .collect(),
        sim,
        supported_modes: manager
            .property_as::<Vec<(u32, u32)>>(path, MODEM, "SupportedModes")
            .unwrap_or_default(),
        current_modes: manager
            .property_as::<(u32, u32)>(path, MODEM, "CurrentModes")
            .unwrap_or((0, 0)),
    }
}

// ---- calls --------------------------------------------------------------------------------------------------------

/// `Sim.SendPin(pin)`.
pub async fn send_pin(bus: &Bus, sim: &str, pin: &Secret) -> Result<(), Error> {
    bus.call(MM_NAME, sim, SIM, "SendPin", &(pin.expose(),))
        .await
        .map(|_| ())
}

/// `Sim.SendPuk(puk, pin)`: the PUK and a new PIN.
pub async fn send_puk(bus: &Bus, sim: &str, puk: &Secret, pin: &Secret) -> Result<(), Error> {
    bus.call(MM_NAME, sim, SIM, "SendPuk", &(puk.expose(), pin.expose()))
        .await
        .map(|_| ())
}

/// `Modem.SetCurrentModes((allowed, preferred))`.
pub async fn set_modes(bus: &Bus, modem: &str, allowed: u32, preferred: u32) -> Result<(), Error> {
    bus.call(
        MM_NAME,
        modem,
        MODEM,
        "SetCurrentModes",
        &((allowed, preferred),),
    )
    .await
    .map(|_| ())
}

/// An operator `Modem3gpp.Scan` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operator {
    /// `operator-code` (MCC and MNC).
    pub code: String,
    /// `operator-long`, else `operator-short`, else the code.
    pub name: String,
    /// `status`: 0 unknown, 1 available, 2 current, 3 forbidden.
    pub status: u32,
    /// `access-technology` (a bit of `AccessTechnologies`).
    pub access: u32,
}

impl Operator {
    /// The operator in a choice's words: "Name, 4G (LTE), current".
    pub fn label(&self) -> String {
        let mut parts = vec![self.name.clone()];
        let access = access_text(self.access);
        if !access.is_empty() {
            parts.push(access.to_owned());
        }
        match self.status {
            2 => parts.push("current".to_owned()),
            3 => parts.push("forbidden".to_owned()),
            _ => {}
        }
        parts.join(", ")
    }
}

/// `Modem3gpp.Scan()`: the networks in range. It takes a while (the modem listens on every band).
pub async fn scan(bus: &Bus, modem: &str) -> Result<Vec<Operator>, Error> {
    let reply = bus.call(MM_NAME, modem, MODEM_3GPP, "Scan", &()).await?;
    let (results,): (Vec<std::collections::HashMap<String, OwnedValue>>,) = reply
        .body()
        .deserialize()
        .map_err(|error| Error::wrong_type("the reply of Scan", "aa{sv}", &error.to_string()))?;
    let mut operators = Vec::new();
    for mut entry in results {
        let mut string = |key: &str| {
            entry
                .remove(key)
                .and_then(|value| String::try_from(value).ok())
                .unwrap_or_default()
        };
        let (code, long, short) = (
            string("operator-code"),
            string("operator-long"),
            string("operator-short"),
        );
        let name = if !long.is_empty() {
            long
        } else if !short.is_empty() {
            short
        } else {
            code.clone()
        };
        let number = |value: Option<OwnedValue>| {
            value
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(0)
        };
        operators.push(Operator {
            code,
            name,
            status: number(entry.remove("status")),
            access: number(entry.remove("access-technology")),
        });
    }
    // Forbidden networks cannot be chosen; the same operator on several technologies is listed once per technology.
    operators.retain(|operator| operator.status != 3 && !operator.code.is_empty());
    Ok(operators)
}

/// `Modem3gpp.Register(code)`: `""` registers with the home network (automatic selection).
pub async fn register(bus: &Bus, modem: &str, code: &str) -> Result<(), Error> {
    bus.call(MM_NAME, modem, MODEM_3GPP, "Register", &(code,))
        .await
        .map(|_| ())
}

#[cfg(test)]
mod tests;
