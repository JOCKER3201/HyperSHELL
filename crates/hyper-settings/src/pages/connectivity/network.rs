// hyper-shell, no QML counterpart: the Network pages' connection to NetworkManager (docs/SETTINGS.md section 5.9) on
// hypertk-svc-network: one state per window that the Wi-Fi, Wired, VPN and Hotspot pages share: what NetworkManager
// reports as plain values, and the actions the pages send (connect, forget, hotspot, ...), whose failures end up in the
// snackbar. Passwords are `hypertk_dbus::Secret`s from the prompt to the service and nowhere else.
//
// Owner: settings-connectivity.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use hypertk::Prop;
use hypertk::core::Subscription;
use hypertk_dbus::zvariant::{OwnedValue, Value};
use hypertk_dbus::{Bus, Secret};
use hypertk_svc_network::{
    ActiveState, ConnectionFailure, ConnectionSettings, DeviceState, DeviceType, HotspotState,
    Ip4Address, ManagerState, NetworkChange, NetworkManager, ScanHandle, VpnProfile, WifiNetwork,
    WifiSecurity,
};

use crate::data::StoreError;
use crate::frame::overlay::{PromptField, PromptSpec, PromptValue};
use crate::page::{Availability, PageContext};
use crate::services::Services;

use super::enterprise::{
    EnterpriseRequest, enterprise_form, enterprise_request, enterprise_settings,
};
use super::qr;
use super::status::{Kind, Kinds, Preference, Ranking, apply_preference, preference_of};
use super::support::{PageState, Ui, describe, form_async, prompt_async, ui_of};
use super::vpn::wireguard;

/// NetworkManager is not on the bus.
pub const NO_NETWORK_MANAGER: &str = "NetworkManager is not running";
/// Shown while the connection is made.
pub const CONNECTING: &str = "Connecting to NetworkManager";

/// A saved Wi-Fi profile.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedWifi {
    /// The profile's object path.
    pub path: String,
    /// The profile's uuid.
    pub uuid: String,
    /// The network name.
    pub name: String,
    /// The SSID bytes.
    pub ssid: Vec<u8>,
    /// `connection.autoconnect`.
    pub autoconnect: bool,
    /// A visible network has this name.
    pub in_range: bool,
    /// The security the profile asks for (`802-11-wireless-security`).
    pub security: WifiSecurity,
    /// `connection.timestamp`: seconds since the epoch of the profile's last activation (0: never); the latest of the
    /// network's profiles.
    pub timestamp: u64,
}

/// The Wi-Fi device and what it sees.
#[derive(Clone, Debug, PartialEq)]
pub struct WifiView {
    /// The device's object path.
    pub device: String,
    /// Its interface name.
    pub interface: String,
    /// Its state.
    pub state: DeviceState,
    /// The visible networks, grouped by name, sorted for the list.
    pub networks: Vec<WifiNetwork>,
    /// Its IPv4 addresses.
    pub ip4: Vec<Ip4Address>,
    /// Its IPv4 gateway (`""`: none).
    pub gateway: String,
    /// Its hardware address.
    pub hw_address: String,
    /// The current bit rate in kbit/s (0: not connected).
    pub bitrate: u32,
    /// Whether the radio is switched off (`WirelessEnabled` false).
    pub radio_off: bool,
}

/// An Ethernet device.
#[derive(Clone, Debug, PartialEq)]
pub struct WiredView {
    /// The device's object path.
    pub path: String,
    /// Its interface name.
    pub interface: String,
    /// Its state.
    pub state: DeviceState,
    /// The link speed in Mbit/s.
    pub speed: Option<u32>,
    /// Its IPv4 addresses.
    pub ip4: Vec<Ip4Address>,
    /// Its IPv4 gateway.
    pub gateway: String,
    /// Its hardware address.
    pub hw_address: String,
    /// Its kernel driver (`""`: not known).
    pub driver: String,
    /// The profiles that could be activated on it.
    pub profiles: Vec<String>,
    /// The profile whose settings the page edits: the active one, else the most recently used.
    pub profile: Option<String>,
}

/// A saved Ethernet profile.
#[derive(Clone, Debug, PartialEq)]
pub struct WiredProfile {
    /// The profile's object path.
    pub path: String,
    /// The profile's uuid.
    pub uuid: String,
    /// Its name (`connection.id`).
    pub name: String,
    /// The interface it is bound to (`""`: any).
    pub interface: String,
    /// An active connection uses it (up or coming up).
    pub active: bool,
    /// `connection.autoconnect`.
    pub autoconnect: bool,
}

/// What the access point form asks for.
pub struct MobileRequest {
    /// The modem's device (the profile is activated on it when it is new).
    pub device: String,
    /// The profile to change (`None`: a new one).
    pub profile: Option<String>,
    /// The profile's name when it is new.
    pub name: String,
    /// The access point name.
    pub apn: String,
    /// The user name (`""`: none).
    pub username: String,
    /// The password (`None`: keep the profile's own, or none for a new profile).
    pub password: Option<Secret>,
}

/// Puts the request's access point into a profile's `gsm` setting (the user name goes when empty; a password that was
/// not typed stays).
pub fn apply_access_point(settings: &mut ConnectionSettings, request: &MobileRequest) {
    settings.set("gsm", "apn", owned_text(&request.apn));
    if request.username.is_empty() {
        settings.remove("gsm", "username");
        settings.remove("gsm", "password");
    } else {
        settings.set("gsm", "username", owned_text(&request.username));
        if let Some(password) = &request.password {
            settings.set_secret("gsm", "password", password);
        }
    }
}

/// A modem as NetworkManager sees it (the data connection is its).
#[derive(Clone, Debug, PartialEq)]
pub struct ModemDevice {
    /// The device's object path.
    pub path: String,
    /// Its interface name (the modem's primary port).
    pub interface: String,
    /// The interface the data flows on (`wwan0`; `""` before a connection).
    pub ip_interface: String,
    /// Its state.
    pub state: DeviceState,
    /// Its IPv4 addresses.
    pub ip4: Vec<Ip4Address>,
    /// The profiles that could be activated on it.
    pub profiles: Vec<String>,
    /// The profile the page acts on: the active one, else the most recently used.
    pub profile: Option<String>,
}

/// A mobile broadband profile (`gsm` or `cdma`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobileProfile {
    /// The profile's object path.
    pub path: String,
    /// The profile's uuid.
    pub uuid: String,
    /// Its name.
    pub name: String,
    /// `gsm.apn` (`""`: none; NetworkManager picks the provider's own).
    pub apn: String,
    /// `gsm.username`.
    pub username: String,
    /// `gsm.home-only`: no data while roaming.
    pub home_only: bool,
    /// `connection.autoconnect`.
    pub autoconnect: bool,
    /// An active connection uses it (up or coming up).
    pub active: bool,
}

/// What NetworkManager reports, as plain values.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetView {
    /// The manager's state.
    pub manager: ManagerState,
    /// The Wi-Fi device, when there is one.
    pub wifi: Option<WifiView>,
    /// The Ethernet devices.
    pub wired: Vec<WiredView>,
    /// The saved Ethernet profiles, by name.
    pub wired_profiles: Vec<WiredProfile>,
    /// The VPN and WireGuard profiles.
    pub vpns: Vec<VpnProfile>,
    /// The hotspot.
    pub hotspot: HotspotState,
    /// The hotspot profile's band (`bg`, `a`, `""`: automatic).
    pub hotspot_band: String,
    /// The hotspot profile's channel (0: automatic).
    pub hotspot_channel: u32,
    /// The hotspot profile has no security: anyone can join.
    pub hotspot_open: bool,
    /// The saved Wi-Fi profiles (the hotspot's left out).
    pub saved: Vec<SavedWifi>,
    /// `PrimaryConnectionType` (`""`: no primary connection).
    pub primary_type: String,
    /// The primary connection's name (`""`: none).
    pub primary_name: String,
    /// Which kinds of device there are.
    pub kinds: Kinds,
    /// The connection preference the saved profiles say.
    pub preference: Preference,
    /// The modems.
    pub modems: Vec<ModemDevice>,
    /// The mobile broadband profiles, by name.
    pub mobile_profiles: Vec<MobileProfile>,
}

/// The hex of an SSID's bytes: a network's id in rows.
pub fn ssid_id(ssid: &[u8]) -> String {
    ssid.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The visible networks in the list's order: the connected one, then the saved ones by signal, then the rest by signal;
/// ties by name.
pub fn sorted_networks(mut networks: Vec<WifiNetwork>) -> Vec<WifiNetwork> {
    networks.retain(|network| !network.ssid.is_empty());
    networks.sort_by(|a, b| {
        let rank = |network: &WifiNetwork| match (network.connected, network.known) {
            (true, _) => 0,
            (false, true) => 1,
            (false, false) => 2,
        };
        rank(a)
            .cmp(&rank(b))
            .then(b.strength.total_cmp(&a.strength))
            .then_with(|| a.name.cmp(&b.name))
    });
    networks
}

/// Reads everything the pages show.
pub fn read_view(nm: &NetworkManager) -> NetView {
    let devices = nm.devices();
    let manager = nm.manager();
    let wifi = devices
        .iter()
        .find(|device| device.device_type == DeviceType::Wifi && device.real)
        .map(|device| WifiView {
            device: device.path.clone(),
            interface: device.interface.clone(),
            state: device.state,
            networks: sorted_networks(nm.wifi_networks(&device.path)),
            ip4: device.ip4_addresses.clone(),
            gateway: device.ip4_gateway.clone(),
            hw_address: device.hw_address.clone(),
            bitrate: device.wifi.as_ref().map_or(0, |wifi| wifi.bitrate),
            radio_off: !manager.wireless_enabled,
        });
    let wired = devices
        .iter()
        .filter(|device| device.device_type == DeviceType::Ethernet && device.real)
        .map(|device| WiredView {
            path: device.path.clone(),
            interface: device.interface.clone(),
            state: device.state,
            speed: device.wired_speed,
            ip4: device.ip4_addresses.clone(),
            gateway: device.ip4_gateway.clone(),
            hw_address: device.hw_address.clone(),
            driver: device.driver.clone(),
            profiles: device.available_connections.clone(),
            profile: best_profile(
                nm,
                device.active_connection.as_deref(),
                &device.available_connections,
            ),
        })
        .collect();
    let visible: Vec<&[u8]> = wifi
        .as_ref()
        .map(|wifi| wifi.networks.iter().map(|n| n.ssid.as_slice()).collect())
        .unwrap_or_default();
    let mut saved = Vec::new();
    let mut seen = BTreeSet::new();
    for connection in nm.connections() {
        let settings = &connection.settings;
        if settings.connection_type().as_deref() != Some("802-11-wireless")
            || settings.wifi_mode().as_deref() == Some("ap")
        {
            continue;
        }
        let ssid = settings.ssid().unwrap_or_default();
        if !seen.insert(ssid.clone()) {
            // Another profile of the same network: the row shows the latest use of any of them.
            if let Some(entry) = saved
                .iter_mut()
                .find(|entry: &&mut SavedWifi| entry.ssid == ssid)
            {
                entry.timestamp = entry.timestamp.max(settings.timestamp());
            }
            continue;
        }
        saved.push(SavedWifi {
            path: connection.path.clone(),
            uuid: connection.uuid(),
            name: String::from_utf8_lossy(&ssid).into_owned(),
            in_range: visible.contains(&ssid.as_slice()),
            autoconnect: settings.autoconnect(),
            security: WifiSecurity::from_settings(settings),
            timestamp: settings.timestamp(),
            ssid,
        });
    }
    saved.sort_by(|a, b| {
        b.in_range
            .cmp(&a.in_range)
            .then_with(|| a.name.cmp(&b.name))
    });
    let hotspot = nm.hotspot();
    let hotspot_profile = hotspot
        .profile
        .as_deref()
        .and_then(|uuid| nm.connection_by_uuid(uuid));
    let hotspot_band = hotspot_profile
        .as_ref()
        .and_then(|connection| connection.settings.get_str("802-11-wireless", "band"))
        .unwrap_or_default();
    let hotspot_channel = hotspot_profile
        .as_ref()
        .and_then(|connection| connection.settings.get_u64("802-11-wireless", "channel"))
        .and_then(|channel| u32::try_from(channel).ok())
        .unwrap_or(0);
    // A hotspot profile without a key management is an open network.
    let hotspot_open = hotspot_profile
        .as_ref()
        .is_some_and(|connection| connection.settings.key_mgmt().is_none());
    let actives = nm.active_connections();
    let mut wired_profiles: Vec<WiredProfile> = nm
        .connections()
        .into_iter()
        .filter(|connection| {
            connection.settings.connection_type().as_deref() == Some("802-3-ethernet")
        })
        .map(|connection| WiredProfile {
            active: actives.iter().any(|active| {
                active.connection == connection.path
                    && matches!(
                        active.state,
                        ActiveState::Activated | ActiveState::Activating
                    )
            }),
            uuid: connection.uuid(),
            name: connection.id(),
            interface: connection.settings.interface_name().unwrap_or_default(),
            autoconnect: connection.settings.autoconnect(),
            path: connection.path,
        })
        .collect();
    wired_profiles.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    let (primary_type, primary_name) = match manager
        .primary_connection
        .as_deref()
        .and_then(|path| nm.active_connection(path))
    {
        Some(active) => (
            if manager.primary_connection_type.is_empty() {
                active.connection_type.clone()
            } else {
                manager.primary_connection_type.clone()
            },
            active.id,
        ),
        None => (String::new(), String::new()),
    };
    let kinds = Kinds {
        ethernet: devices
            .iter()
            .any(|device| device.device_type == DeviceType::Ethernet && device.real),
        wifi: devices
            .iter()
            .any(|device| device.device_type == DeviceType::Wifi && device.real),
        cellular: devices
            .iter()
            .any(|device| device.device_type == DeviceType::Modem && device.real),
    };
    let modems = devices
        .iter()
        .filter(|device| device.device_type == DeviceType::Modem && device.real)
        .map(|device| ModemDevice {
            path: device.path.clone(),
            interface: device.interface.clone(),
            ip_interface: device.ip_interface.clone(),
            state: device.state,
            ip4: device.ip4_addresses.clone(),
            profiles: device.available_connections.clone(),
            profile: best_mobile_profile(
                nm,
                device.active_connection.as_deref(),
                &device.available_connections,
            ),
        })
        .collect();
    let mut mobile_profiles: Vec<MobileProfile> = nm
        .connections()
        .into_iter()
        .filter(|connection| matches!(connection.connection_type().as_str(), "gsm" | "cdma"))
        .map(|connection| MobileProfile {
            active: actives.iter().any(|active| {
                active.connection == connection.path
                    && matches!(
                        active.state,
                        ActiveState::Activated | ActiveState::Activating
                    )
            }),
            uuid: connection.uuid(),
            name: connection.id(),
            apn: connection
                .settings
                .get_str("gsm", "apn")
                .unwrap_or_default(),
            username: connection
                .settings
                .get_str("gsm", "username")
                .unwrap_or_default(),
            home_only: connection
                .settings
                .get_bool("gsm", "home-only")
                .unwrap_or(false),
            autoconnect: connection.settings.autoconnect(),
            path: connection.path,
        })
        .collect();
    mobile_profiles.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    let rankings: Vec<Ranking> = nm
        .connections()
        .iter()
        .filter_map(|connection| Ranking::of(&connection.settings))
        .collect();
    NetView {
        manager,
        primary_type,
        primary_name,
        modems,
        mobile_profiles,
        kinds,
        preference: preference_of(&rankings),
        wifi,
        wired,
        wired_profiles,
        vpns: nm.vpn_profiles(),
        hotspot,
        hotspot_band,
        hotspot_channel,
        hotspot_open,
        saved,
    }
}

/// The profile of a device the pages act on: the active connection's, else the most recently used one.
pub fn best_profile(
    nm: &NetworkManager,
    active: Option<&str>,
    profiles: &[String],
) -> Option<String> {
    if let Some(connection) = active
        .and_then(|path| nm.active_connection(path))
        .map(|active| active.connection)
        && profiles.contains(&connection)
    {
        return Some(connection);
    }
    profiles
        .iter()
        .max_by_key(|path| {
            nm.connection(path)
                .map_or(0, |connection| connection.settings.timestamp())
        })
        .cloned()
}

/// [`best_profile`] over the mobile broadband profiles of a modem's device (`gsm` and `cdma` only).
pub fn best_mobile_profile(
    nm: &NetworkManager,
    active: Option<&str>,
    profiles: &[String],
) -> Option<String> {
    let mobile: Vec<String> = profiles
        .iter()
        .filter(|path| {
            nm.connection(path).is_some_and(|connection| {
                matches!(connection.connection_type().as_str(), "gsm" | "cdma")
            })
        })
        .cloned()
        .collect();
    best_profile(nm, active, &mobile)
}

/// A boolean as a D-Bus value.
pub fn owned_bool(value: bool) -> OwnedValue {
    OwnedValue::try_from(Value::from(value)).expect("a boolean is a plain value")
}

/// A 32-bit integer as a D-Bus value.
pub fn owned_i32(value: i32) -> OwnedValue {
    OwnedValue::try_from(Value::from(value)).expect("an integer is a plain value")
}

/// A 64-bit integer as a D-Bus value.
pub fn owned_i64(value: i64) -> OwnedValue {
    OwnedValue::try_from(Value::from(value)).expect("an integer is a plain value")
}

/// A string as a D-Bus value.
pub fn owned_text(value: &str) -> OwnedValue {
    OwnedValue::try_from(Value::from(value.to_owned())).expect("a string is a plain value")
}

/// The state of the Network pages.
pub struct NetworkState {
    ui: Rc<dyn Ui>,
    services: Rc<Services>,
    nm: RefCell<Option<NetworkManager>>,
    bus: RefCell<Option<Bus>>,
    subscription: RefCell<Option<Subscription>>,
    scan: RefCell<Option<ScanHandle>>,
    /// What the pages can use.
    pub availability: Prop<Availability>,
    /// What NetworkManager reports.
    pub view: Prop<NetView>,
    /// Counts every re-read of NetworkManager: what the view leaves out (the settings of a profile) is read from the
    /// service's cache, and what shows it follows this.
    pub revision: Prop<u64>,
    /// The ids of the networks a connect request is under way for.
    pub pending: Prop<BTreeSet<String>>,
    /// The hotspot's name typed before it has a profile.
    pub draft_name: Prop<String>,
    /// The hotspot's password typed before it has a profile.
    draft_password: RefCell<Secret>,
    /// The network whose activation failed for lack of a secret is asked again once.
    prompting: RefCell<BTreeSet<String>>,
    /// The id of the network the last connect started on (for the failure that follows it).
    last_attempt: RefCell<Option<String>>,
    this: Weak<NetworkState>,
}

impl NetworkState {
    /// A state that is not connected yet.
    pub fn new(services: Rc<Services>, ui: Rc<dyn Ui>) -> Rc<NetworkState> {
        Rc::new_cyclic(|this| NetworkState {
            ui,
            services,
            nm: RefCell::new(None),
            bus: RefCell::new(None),
            subscription: RefCell::new(None),
            scan: RefCell::new(None),
            availability: Prop::new(Availability::Unavailable(CONNECTING.to_owned())),
            view: Prop::new(NetView::default()),
            revision: Prop::new(0),
            pending: Prop::new(BTreeSet::new()),
            draft_name: Prop::new(String::new()),
            draft_password: RefCell::new(Secret::empty()),
            prompting: RefCell::new(BTreeSet::new()),
            last_attempt: RefCell::new(None),
            this: this.clone(),
        })
    }

    /// Connects to the system bus, then to NetworkManager.
    pub fn start(&self) {
        let weak = self.this.clone();
        let services = self.services.clone();
        self.services.spawn(async move {
            let bus = match services.system_bus().await {
                Ok(bus) => bus,
                Err(error) => {
                    log::debug!("settings: network: system bus: {error}");
                    if let Some(state) = weak.upgrade() {
                        state
                            .availability
                            .set(Availability::Unavailable(NO_NETWORK_MANAGER.to_owned()));
                    }
                    return;
                }
            };
            let Some(state) = weak.upgrade() else { return };
            match NetworkManager::new(&bus) {
                Ok(nm) => state.attach(nm, Some(bus)),
                Err(error) => {
                    log::debug!("settings: network: {error}");
                    state
                        .availability
                        .set(Availability::Unavailable(NO_NETWORK_MANAGER.to_owned()));
                }
            }
        });
    }

    /// Follows a NetworkManager connection.
    pub fn attach(&self, nm: NetworkManager, bus: Option<Bus>) {
        let weak = self.this.clone();
        let subscription = nm.subscribe(move |change| {
            if let Some(state) = weak.upgrade() {
                state.changed(change);
            }
        });
        *self.nm.borrow_mut() = Some(nm);
        *self.bus.borrow_mut() = bus;
        *self.subscription.borrow_mut() = Some(subscription);
        self.refresh();
    }

    fn changed(&self, change: &NetworkChange) {
        if let NetworkChange::DeviceFailed { reason, .. } = change {
            self.activation_failed(ConnectionFailure::from_reason(*reason));
        }
        self.refresh();
    }

    /// Reads NetworkManager again.
    pub fn refresh(&self) {
        let nm = self.nm.borrow().clone();
        let Some(nm) = nm else { return };
        if !nm.is_available() {
            self.availability
                .set(Availability::Unavailable(NO_NETWORK_MANAGER.to_owned()));
            self.view.set(NetView::default());
            return;
        }
        self.availability.set(Availability::Available);
        self.view.set(read_view(&nm));
        self.revision.update(|revision| *revision += 1);
    }

    /// The service (`None` before it connected).
    pub fn manager(&self) -> Option<NetworkManager> {
        self.nm.borrow().clone()
    }

    /// The system bus the service runs on.
    pub fn bus(&self) -> Option<Bus> {
        self.bus.borrow().clone()
    }

    /// The window's messages.
    pub fn ui(&self) -> &Rc<dyn Ui> {
        &self.ui
    }

    /// Runs `future` on the loop; its failure ends up in the log and the snackbar as "Could not `what`: ...".
    pub fn run<F>(&self, what: &'static str, future: F)
    where
        F: Future<Output = Result<(), hypertk_svc_network::Error>> + 'static,
    {
        let ui = self.ui.clone();
        let weak = self.this.clone();
        self.services.spawn(async move {
            if let Err(error) = future.await {
                log::warn!("settings: network: could not {what}: {error}");
                ui.toast(&format!("Could not {what}: {}", describe(&error)));
            }
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
    }

    // ---- Wi-Fi -------------------------------------------------------------------------------------------------

    /// Switches the Wi-Fi radio (`WirelessEnabled`).
    pub fn set_wifi_enabled(&self, enabled: bool) {
        if let Some(nm) = self.manager() {
            self.run("switch Wi-Fi", async move {
                nm.set_wireless_enabled(enabled).await
            });
        }
    }

    /// Scans while the Wi-Fi page shows (`RequestScan` now and every few seconds).
    pub fn set_scanning(&self, on: bool) {
        if !on {
            *self.scan.borrow_mut() = None;
            return;
        }
        let device = self
            .view
            .with(|view| view.wifi.as_ref().map(|w| w.device.clone()));
        let (Some(nm), Some(device)) = (self.manager(), device) else {
            return;
        };
        if self.scanning() {
            return;
        }
        match nm.start_scanning(&device) {
            Ok(handle) => *self.scan.borrow_mut() = Some(handle),
            Err(error) => log::debug!("settings: network: scan: {error}"),
        }
    }

    /// Whether a scan runs.
    pub fn scanning(&self) -> bool {
        self.scan.borrow().is_some()
    }

    fn network(&self, id: &str) -> Option<(String, WifiNetwork)> {
        self.view.with(|view| {
            let wifi = view.wifi.as_ref()?;
            wifi.networks
                .iter()
                .find(|network| ssid_id(&network.ssid) == id)
                .map(|network| (wifi.device.clone(), network.clone()))
        })
    }

    fn set_pending(&self, id: &str, on: bool) {
        self.pending.update(|pending| {
            if on {
                pending.insert(id.to_owned());
            } else {
                pending.remove(id);
            }
        });
    }

    /// A tap on a network: disconnects the connected one; connects another (asking for the password of a secured
    /// network that has no profile).
    pub fn toggle_network(&self, id: &str) {
        let Some((device, network)) = self.network(id) else {
            return;
        };
        let Some(nm) = self.manager() else { return };
        if network.connected {
            self.run("disconnect from the network", async move {
                nm.disconnect_wifi(&device, &network.ssid).await
            });
            return;
        }
        self.connect_network(id, None);
    }

    /// Connects to a visible network; `secret` is its password when the caller has it.
    pub fn connect_network(&self, id: &str, secret: Option<Secret>) {
        let Some((device, network)) = self.network(id) else {
            return;
        };
        let Some(nm) = self.manager() else { return };
        let ui = self.ui.clone();
        let weak = self.this.clone();
        let id = id.to_owned();
        self.services.spawn(async move {
            let Some(state) = weak.upgrade() else { return };
            if network.security.is_enterprise() && !network.known {
                // An enterprise network that has no profile: ask for the 802.1X settings and make one.
                let Some(answers) = form_async(&*ui, enterprise_form(&network.name)).await else {
                    return;
                };
                let suite_b = network.security == WifiSecurity::Wpa3SuiteB192;
                match enterprise_request(network.ssid.clone(), suite_b, answers) {
                    Ok(request) => {
                        state.set_pending(&id, true);
                        let result = add_enterprise(&nm, &device, &request, false).await;
                        if let Some(state) = weak.upgrade() {
                            state.set_pending(&id, false);
                            state.refresh();
                        }
                        if let Err(error) = result {
                            log::warn!("settings: network: connect: {error}");
                            ui.toast(&format!(
                                "Could not connect to {}: {}",
                                network.name,
                                describe(&error)
                            ));
                        }
                    }
                    Err(message) => ui.toast(&message),
                }
                return;
            }
            let mut secret = secret;
            if secret.is_none() && network.security.needs_password() && !network.known {
                match ask_password(&*ui, &network.name, false).await {
                    Some(answer) => secret = Some(answer),
                    None => return,
                }
            }
            *state.last_attempt.borrow_mut() = Some(id.clone());
            state.set_pending(&id, true);
            let result = nm
                .connect_wifi(&device, &network.ssid, secret.as_ref())
                .await;
            if let Some(state) = weak.upgrade() {
                state.set_pending(&id, false);
                state.refresh();
            }
            if let Err(error) = result {
                log::warn!("settings: network: connect: {error}");
                ui.toast(&format!(
                    "Could not connect to {}: {}",
                    network.name,
                    describe(&error)
                ));
            }
        });
    }

    /// The last connect failed for lack of a (valid) secret: asks for the password once and tries again.
    fn activation_failed(&self, failure: ConnectionFailure) {
        if failure != ConnectionFailure::NoSecrets {
            return;
        }
        let Some(id) = self.last_attempt.borrow().clone() else {
            return;
        };
        let Some((_, network)) = self.network(&id) else {
            return;
        };
        if !network.security.needs_password() || !self.prompting.borrow_mut().insert(id.clone()) {
            return;
        }
        let ui = self.ui.clone();
        let weak = self.this.clone();
        self.services.spawn(async move {
            let answer = ask_password(&*ui, &network.name, true).await;
            let Some(state) = weak.upgrade() else { return };
            state.prompting.borrow_mut().remove(&id);
            if let Some(secret) = answer {
                state.connect_network(&id, Some(secret));
            }
        });
    }

    /// Forgets a visible or saved network by SSID (every profile of it).
    pub fn forget_network(&self, ssid: Vec<u8>) {
        let device = self
            .view
            .with(|view| view.wifi.as_ref().map(|w| w.device.clone()));
        let (Some(nm), Some(device)) = (self.manager(), device) else {
            return;
        };
        self.run("forget the network", async move {
            nm.forget_wifi(&device, &ssid).await
        });
    }

    /// Forgets a saved network: deletes every Wi-Fi station profile of this SSID, whichever device it is bound to
    /// (the Known networks list shows one row per SSID, so one deletion must remove the row).
    pub fn forget_saved(&self, ssid: Vec<u8>) {
        let Some(nm) = self.manager() else { return };
        let paths: Vec<String> = nm
            .connections()
            .iter()
            .filter(|connection| {
                let settings = &connection.settings;
                settings.connection_type().as_deref() == Some("802-11-wireless")
                    && settings.wifi_mode().as_deref() != Some("ap")
                    && settings.ssid().as_deref() == Some(ssid.as_slice())
            })
            .map(|connection| connection.path.clone())
            .collect();
        self.run("forget the network", async move {
            for path in paths {
                nm.delete_connection(&path).await?;
            }
            Ok(())
        });
    }

    /// The user's name, when the session knows it (a profile can be limited to it).
    pub fn user(&self) -> Option<String> {
        self.services.config().user.clone()
    }

    /// Changes a profile's settings: reads them, applies `edit`, saves them, reads them again (the pages follow the
    /// profile's cache). NetworkManager applies the change to an active connection at its next activation.
    pub fn edit_profile(&self, path: String, edit: impl FnOnce(&mut ConnectionSettings) + 'static) {
        let Some(nm) = self.manager() else { return };
        self.run("change the profile", async move {
            let mut settings = nm.connection_settings(&path).await?;
            edit(&mut settings);
            nm.update_connection(&path, &settings).await?;
            nm.connection_settings(&path).await.map(|_| ())
        });
    }

    /// Sets `connection.autoconnect` of a profile.
    pub fn set_autoconnect(&self, path: String, on: bool) {
        let Some(nm) = self.manager() else { return };
        self.run("change the profile", async move {
            let mut settings = nm.connection_settings(&path).await?;
            settings.set("connection", "autoconnect", owned_bool(on));
            nm.update_connection(&path, &settings).await
        });
    }

    /// Connects to a hidden network: a new profile with `hidden`, activated on the Wi-Fi device. `security` is what
    /// the user chose (a hidden network does not announce it); `password` is its PSK, SAE password or WEP key.
    pub fn connect_hidden(&self, name: String, security: WifiSecurity, password: Option<Secret>) {
        let device = self
            .view
            .with(|view| view.wifi.as_ref().map(|w| w.device.clone()));
        let (Some(nm), Some(device)) = (self.manager(), device) else {
            return;
        };
        self.run("connect to the hidden network", async move {
            let mut settings =
                ConnectionSettings::wifi_station(name.as_bytes(), security, password.as_ref())?;
            settings.set("802-11-wireless", "hidden", owned_bool(true));
            let path = nm.add_connection(&settings).await?;
            nm.activate_connection(&path, Some(&device), None).await?;
            Ok(())
        });
    }

    /// Connects to a hidden enterprise network: a new profile with `hidden` and the request's 802.1X settings.
    pub fn connect_hidden_enterprise(&self, request: EnterpriseRequest) {
        let device = self
            .view
            .with(|view| view.wifi.as_ref().map(|w| w.device.clone()));
        let (Some(nm), Some(device)) = (self.manager(), device) else {
            return;
        };
        self.run("connect to the hidden network", async move {
            add_enterprise(&nm, &device, &request, true).await
        });
    }

    // ---- profiles ----------------------------------------------------------------------------------------------

    /// Deletes a saved profile (`Settings.Connection.Delete`; NetworkManager takes an active connection of it down).
    pub fn delete_profile(&self, path: String, what: &'static str) {
        let Some(nm) = self.manager() else { return };
        self.run(what, async move { nm.delete_connection(&path).await });
    }

    /// Deletes a VPN profile.
    pub fn delete_vpn(&self, uuid: &str) {
        let path = self
            .manager()
            .and_then(|nm| nm.connection_by_uuid(uuid))
            .map(|connection| connection.path);
        if let Some(path) = path {
            self.delete_profile(path, "delete the VPN");
        }
    }

    /// Imports a WireGuard configuration file as a VPN profile named `name` (`""`: the file's name without its
    /// extension). The profile is not switched on. The file's text is a secret (it holds the private key): it is read
    /// into a wiped buffer.
    pub fn import_wireguard(&self, file: String, name: String) {
        let Some(nm) = self.manager() else { return };
        let ui = self.ui.clone();
        let weak = self.this.clone();
        let home = self.services.config().home.clone();
        self.services.spawn(async move {
            let result = import_profile(&nm, &file, &name, home.as_deref()).await;
            match result {
                Ok(name) => ui.toast(&format!("Imported “{name}”. Switch it on to connect.")),
                Err(message) => ui.toast(&format!("Could not import the VPN: {message}")),
            }
            if let Some(state) = weak.upgrade() {
                state.refresh();
            }
        });
    }

    /// Activates a saved Ethernet profile on the device that can use it (the one that lists it, else the one it is
    /// bound to, else the first).
    pub fn activate_wired_profile(&self, path: &str) {
        let Some(nm) = self.manager() else { return };
        let device = self.view.with(|view| {
            let interface = view
                .wired_profiles
                .iter()
                .find(|profile| profile.path == path)
                .map(|profile| profile.interface.clone())
                .unwrap_or_default();
            view.wired
                .iter()
                .find(|wired| wired.profiles.iter().any(|p| p == path))
                .or_else(|| {
                    view.wired
                        .iter()
                        .find(|wired| !interface.is_empty() && wired.interface == interface)
                })
                .or_else(|| view.wired.first())
                .map(|wired| wired.path.clone())
        });
        let Some(device) = device else { return };
        let path = path.to_owned();
        self.run("connect the cable", async move {
            nm.activate_connection(&path, Some(&device), None)
                .await
                .map(|_| ())
        });
    }

    // ---- wired and VPN -----------------------------------------------------------------------------------------

    /// Activates the device's most recently used profile, or disconnects the device.
    pub fn set_wired(&self, device: &str, on: bool) {
        let Some(nm) = self.manager() else { return };
        let device = device.to_owned();
        if !on {
            self.run("disconnect the cable", async move {
                nm.disconnect_device(&device).await
            });
            return;
        }
        let profile = self
            .view
            .with(|view| {
                view.wired
                    .iter()
                    .find(|wired| wired.path == device)
                    .cloned()
            })
            .and_then(|wired| best_profile(&nm, None, &wired.profiles));
        let ui = self.ui.clone();
        match profile {
            Some(profile) => self.run("connect the cable", async move {
                nm.activate_connection(&profile, Some(&device), None).await.map(|_| ())
            }),
            None => ui.toast("This device has no connection profile; create one with NetworkManager's own tools."),
        }
    }

    /// Connects or disconnects a VPN profile.
    pub fn set_vpn(&self, uuid: String, on: bool) {
        let Some(nm) = self.manager() else { return };
        if on {
            self.run("connect the VPN", async move {
                nm.connect_vpn(&uuid).await.map(|_| ())
            });
        } else {
            self.run("disconnect the VPN", async move {
                nm.disconnect_vpn(&uuid).await
            });
        }
    }

    // ---- mobile broadband ----------------------------------------------------------------------------------

    /// Switches a modem's mobile data: on makes its profile connect by itself and activates it, off stops that and
    /// disconnects the device (NetworkManager drives ModemManager for the connection, as GNOME's panel does).
    pub fn set_mobile_data(&self, device: &str, on: bool) {
        let Some(nm) = self.manager() else { return };
        let (device, profile) = {
            let device = device.to_owned();
            let profile = self.view.with(|view| {
                view.modems
                    .iter()
                    .find(|modem| modem.path == device)
                    .and_then(|modem| modem.profile.clone())
            });
            (device, profile)
        };
        let Some(profile) = profile else {
            if on {
                self.ui
                    .toast("Set the access point name first: mobile data needs one.");
            }
            return;
        };
        if on {
            self.run("turn mobile data on", async move {
                let mut settings = nm.connection_settings(&profile).await?;
                settings.set("connection", "autoconnect", owned_bool(true));
                nm.update_connection(&profile, &settings).await?;
                nm.activate_connection(&profile, Some(&device), None)
                    .await
                    .map(|_| ())
            });
        } else {
            self.run("turn mobile data off", async move {
                let mut settings = nm.connection_settings(&profile).await?;
                settings.set("connection", "autoconnect", owned_bool(false));
                nm.update_connection(&profile, &settings).await?;
                nm.disconnect_device(&device).await
            });
        }
    }

    /// Activates a saved mobile profile on the modem that lists it (else the first modem).
    pub fn activate_mobile_profile(&self, path: &str) {
        let Some(nm) = self.manager() else { return };
        let device = self.view.with(|view| {
            view.modems
                .iter()
                .find(|modem| modem.profiles.iter().any(|p| p == path))
                .or_else(|| view.modems.first())
                .map(|modem| modem.path.clone())
        });
        let Some(device) = device else {
            self.ui.toast("This device has no modem to connect.");
            return;
        };
        let path = path.to_owned();
        self.run("connect mobile data", async move {
            nm.activate_connection(&path, Some(&device), None)
                .await
                .map(|_| ())
        });
    }

    /// Allows or forbids data while roaming (`gsm.home-only` of the profile).
    pub fn set_mobile_roaming(&self, profile: String, allowed: bool) {
        self.edit_profile(profile, move |settings| {
            settings.set("gsm", "home-only", owned_bool(!allowed));
        });
    }

    /// Saves the access point of a modem: into its profile, or, when it has none, a new profile that is activated
    /// (`connection.type` `gsm`, `gsm.apn`, IPv4 and IPv6 automatic).
    pub fn save_mobile_profile(&self, request: MobileRequest) {
        let Some(nm) = self.manager() else { return };
        match request.profile.clone() {
            Some(path) => self.edit_profile(path, move |settings| {
                apply_access_point(settings, &request);
            }),
            None => {
                let device = request.device.clone();
                self.run("save the access point", async move {
                    let mut settings = ConnectionSettings::default();
                    let name = if request.name.is_empty() {
                        "Mobile broadband".to_owned()
                    } else {
                        request.name.clone()
                    };
                    settings.set("connection", "id", owned_text(&name));
                    settings.set("connection", "type", owned_text("gsm"));
                    settings.set("connection", "autoconnect", owned_bool(true));
                    settings.set("ipv4", "method", owned_text("auto"));
                    settings.set("ipv6", "method", owned_text("auto"));
                    apply_access_point(&mut settings, &request);
                    let path = nm.add_connection(&settings).await?;
                    nm.activate_connection(&path, Some(&device), None)
                        .await
                        .map(|_| ())
                });
            }
        }
    }

    // ---- the connection preference ---------------------------------------------------------------------------

    /// Puts a kind of connection first (DMS's preference, `status.rs`): every saved profile of a kind a preference
    /// touches gets its priority and route metrics, then the devices that are up reapply their settings, which is what
    /// moves the default route now. A kind the machine has no adapter for cannot be preferred.
    pub fn set_preference(&self, preference: Preference) {
        let Some(nm) = self.manager() else { return };
        if let Some(kind) = preference.kind() {
            let has = self.view.with(|view| view.kinds.has(kind));
            if !has {
                self.ui.toast(match kind {
                    Kind::Ethernet => "This device has no wired network adapter.",
                    Kind::Wifi => "This device has no Wi-Fi adapter.",
                    Kind::Cellular => "This device has no mobile broadband modem.",
                });
                return;
            }
        }
        let bus = self.bus();
        self.run("set the connection preference", async move {
            for connection in nm.connections() {
                let Some(kind) = Kind::of(&connection.settings) else {
                    continue;
                };
                let mut settings = nm.connection_settings(&connection.path).await?;
                if apply_preference(&mut settings, kind, preference) {
                    nm.update_connection(&connection.path, &settings).await?;
                }
            }
            if let Some(bus) = bus {
                for device in nm.devices() {
                    if device.state == DeviceState::Activated {
                        reapply(&bus, &device.path).await;
                    }
                }
            }
            Ok(())
        });
    }

    // ---- hotspot -----------------------------------------------------------------------------------------------

    /// Starts or stops the hotspot. Without a profile, one is made from `fallback`'s name and password first.
    pub fn set_hotspot_enabled(&self, enabled: bool, fallback: Option<(String, Secret)>) {
        let Some(nm) = self.manager() else { return };
        let has_profile = self.view.with(|view| view.hotspot.profile.is_some());
        let ui = self.ui.clone();
        self.run("switch the hotspot", async move {
            if enabled && !has_profile {
                match fallback {
                    Some((name, password)) => {
                        nm.configure_hotspot(&name, &password).await?;
                    }
                    None => {
                        ui.toast(
                            "Set a network name and a password of at least 8 characters first.",
                        );
                        return Ok(());
                    }
                }
            }
            nm.set_hotspot_enabled(enabled).await
        });
    }

    /// Sets the hotspot's name and password (a new profile when none exists).
    pub fn configure_hotspot(&self, name: String, password: Secret) {
        if let Some(nm) = self.manager() {
            self.run("save the hotspot", async move {
                nm.configure_hotspot(&name, &password).await.map(|_| ())
            });
        }
    }

    /// The name and password typed so far, when both are there.
    fn draft(&self) -> Option<(String, Secret)> {
        let name = self.draft_name.get_untracked();
        let password = self.draft_password.borrow();
        (!name.is_empty() && !password.is_empty())
            .then(|| (name, Secret::copy_from(password.expose())))
    }

    /// The hotspot switch: starting needs a profile; without one the typed name and password make it.
    ///
    /// The hotspot uses the Wi-Fi device: while that is connected to a network, starting asks first, as DMS does,
    /// because NetworkManager drops that connection.
    pub fn hotspot_toggle(&self, on: bool) {
        let fallback = if on { self.draft() } else { None };
        let (has_profile, running) = self.view.with(|view| {
            (
                view.hotspot.profile.is_some(),
                view.hotspot.enabled || view.hotspot.activating,
            )
        });
        let leaving = self.view.with(|view| {
            view.wifi
                .as_ref()
                .filter(|wifi| wifi.state == DeviceState::Activated)
                .and_then(|wifi| wifi.networks.iter().find(|network| network.connected))
                .map(|network| network.name.clone())
        });
        // Without a profile and without a typed name and password the switch only says what is missing.
        let startable = has_profile || fallback.is_some();
        let Some(name) = leaving.filter(|_| on && !running && startable) else {
            self.set_hotspot_enabled(on, fallback);
            return;
        };
        let weak = self.this.clone();
        self.ui.confirm(
            "Start hotspot?",
            &format!(
                "Starting the hotspot disconnects Wi-Fi from “{name}”. The radio cannot do both at once, so sharing \
                 internet needs another connection such as Ethernet."
            ),
            "Start",
            false,
            Box::new(move || {
                if let Some(state) = weak.upgrade() {
                    state.set_hotspot_enabled(true, fallback);
                }
            }),
        );
    }

    /// The hotspot name row: a new name is kept (and saved with the password when there is one).
    pub fn hotspot_set_name(&self, name: String) -> Result<(), StoreError> {
        let name = name.trim().to_owned();
        hypertk_svc_network::settings::validate_ssid(name.as_bytes())
            .map_err(|error| StoreError::Invalid(describe(&error)))?;
        self.draft_name.set(name.clone());
        let has_profile = self.view.with(|view| view.hotspot.profile.is_some());
        let Some(nm) = self.manager() else {
            return Ok(());
        };
        let open = self.view.with(|view| view.hotspot_open);
        if has_profile && open {
            // An open network has no password to ask for: only the name changes.
            self.run("rename the hotspot", async move {
                let Some(connection) = nm
                    .hotspot()
                    .profile
                    .and_then(|uuid| nm.connection_by_uuid(&uuid))
                    .map(|connection| connection.path)
                else {
                    return Ok(());
                };
                let mut settings = nm.connection_settings(&connection).await?;
                settings.set(
                    "802-11-wireless",
                    "ssid",
                    OwnedValue::try_from(Value::from(name.clone().into_bytes())).expect("bytes"),
                );
                nm.update_connection(&connection, &settings).await?;
                if nm.hotspot().enabled {
                    nm.set_hotspot_enabled(true).await?;
                }
                Ok(())
            });
        } else if has_profile {
            let ui = self.ui.clone();
            self.run("rename the hotspot", async move {
                match nm.hotspot_secrets().await? {
                    // NetworkManager answers with an empty password when it keeps none for the profile.
                    Some((_, password)) if !password.is_empty() => {
                        nm.configure_hotspot(&name, &password).await.map(|_| ())
                    }
                    _ => {
                        ui.toast("Enter the hotspot's password again to rename it.");
                        Ok(())
                    }
                }
            });
        } else if let Some((name, password)) = self.draft() {
            self.configure_hotspot(name, password);
        }
        Ok(())
    }

    /// The hotspot password row: at least 8 characters; saved with the name (a new profile when none exists).
    pub fn hotspot_set_password(&self, password: Secret) -> Result<(), StoreError> {
        hypertk_svc_network::settings::validate_hotspot_password(password.expose())
            .map_err(|error| StoreError::Invalid(describe(&error)))?;
        // The name the user typed last wins over the profile's: a rename that NetworkManager has not announced yet must
        // not be undone by the password that follows it.
        let typed = self.draft_name.get_untracked();
        let name = self.view.with(|view| {
            view.hotspot.profile.is_some().then(|| {
                if typed.is_empty() {
                    view.hotspot.ssid.clone()
                } else {
                    typed.clone()
                }
            })
        });
        match name {
            Some(name) => self.configure_hotspot(name, password),
            None => {
                *self.draft_password.borrow_mut() = password;
                if let Some((name, password)) = self.draft() {
                    self.configure_hotspot(name, password);
                } else {
                    self.ui.toast("Now set the hotspot's network name.");
                }
            }
        }
        Ok(())
    }

    /// Sets the hotspot profile's band (`bg`, `a`, `""`: automatic). A channel that is not on the new band goes (a
    /// channel needs its band).
    pub fn set_hotspot_band(&self, band: &'static str) {
        let Some(nm) = self.manager() else { return };
        let Some(uuid) = self.view.with(|view| view.hotspot.profile.clone()) else {
            return;
        };
        self.run("set the hotspot's band", async move {
            let Some(connection) = nm.connection_by_uuid(&uuid) else {
                return Ok(());
            };
            let mut settings = nm.connection_settings(&connection.path).await?;
            if band.is_empty() {
                settings.remove("802-11-wireless", "band");
            } else {
                settings.set("802-11-wireless", "band", owned_text(band));
            }
            let channel = settings
                .get_u64("802-11-wireless", "channel")
                .and_then(|channel| u32::try_from(channel).ok())
                .unwrap_or(0);
            if channel != 0 && !channel_fits(band, channel) {
                settings.remove("802-11-wireless", "channel");
            }
            nm.update_connection(&connection.path, &settings).await?;
            if nm.hotspot().enabled {
                nm.set_hotspot_enabled(true).await?;
            }
            Ok(())
        });
    }

    /// Sets the hotspot profile's channel (0: automatic). A channel is a setting of a band: the band has to be chosen
    /// first, and the channel has to be one of it.
    pub fn set_hotspot_channel(&self, channel: u32) -> Result<(), StoreError> {
        let band = self.view.with(|view| view.hotspot_band.clone());
        if channel != 0 {
            if band.is_empty() {
                return Err(StoreError::Invalid(
                    "Choose a band first: a channel belongs to a band.".to_owned(),
                ));
            }
            if !channel_fits(&band, channel) {
                return Err(StoreError::Invalid(format!(
                    "Channel {channel} is not on the {} band.",
                    if band == "a" { "5 GHz" } else { "2.4 GHz" }
                )));
            }
        }
        let Some(nm) = self.manager() else {
            return Ok(());
        };
        let Some(uuid) = self.view.with(|view| view.hotspot.profile.clone()) else {
            return Ok(());
        };
        self.run("set the hotspot's channel", async move {
            let Some(connection) = nm.connection_by_uuid(&uuid) else {
                return Ok(());
            };
            let mut settings = nm.connection_settings(&connection.path).await?;
            if channel == 0 {
                settings.remove("802-11-wireless", "channel");
            } else {
                settings.set(
                    "802-11-wireless",
                    "channel",
                    OwnedValue::try_from(Value::from(channel)).expect("a number"),
                );
            }
            nm.update_connection(&connection.path, &settings).await?;
            if nm.hotspot().enabled {
                nm.set_hotspot_enabled(true).await?;
            }
            Ok(())
        });
        Ok(())
    }

    /// Makes the hotspot open (its profile loses its security setting: anyone in range can join) or protects it again
    /// (asks for a password of at least 8 characters and saves it with the name).
    pub fn set_hotspot_open(&self, open: bool) {
        let Some(nm) = self.manager() else { return };
        let Some(uuid) = self.view.with(|view| view.hotspot.profile.clone()) else {
            return;
        };
        if !open {
            let (ui, weak) = (self.ui.clone(), self.this.clone());
            self.services.spawn(async move {
                let Some(password) = ask_new_password(&*ui).await else {
                    return;
                };
                if let Some(state) = weak.upgrade()
                    && let Err(error) = state.hotspot_set_password(password)
                {
                    ui.toast(&error.to_string());
                }
            });
            return;
        }
        self.run("make the hotspot open", async move {
            let Some(connection) = nm.connection_by_uuid(&uuid) else {
                return Ok(());
            };
            let mut settings = nm.connection_settings(&connection.path).await?;
            settings.map.remove("802-11-wireless-security");
            nm.update_connection(&connection.path, &settings).await?;
            if nm.hotspot().enabled {
                nm.set_hotspot_enabled(true).await?;
            }
            Ok(())
        });
    }

    /// The text of the hotspot's join code and its name: from the profile and its stored password. `None` when the
    /// hotspot has no profile; an error sentence when the password cannot be read.
    pub async fn hotspot_join_code(&self) -> Result<Option<(String, String)>, String> {
        let Some(nm) = self.manager() else {
            return Ok(None);
        };
        let (open, ssid) = self.view.with(|view| {
            (
                view.hotspot_open,
                view.hotspot
                    .profile
                    .is_some()
                    .then(|| view.hotspot.ssid.clone()),
            )
        });
        let Some(ssid) = ssid else { return Ok(None) };
        if open {
            return Ok(Some((
                ssid.clone(),
                qr::wifi_payload(&ssid, qr::Auth::Open, "", false),
            )));
        }
        match nm
            .hotspot_secrets()
            .await
            .map_err(|error| describe(&error))?
        {
            Some((_, password)) if !password.is_empty() => Ok(Some((
                ssid.clone(),
                qr::wifi_payload(&ssid, qr::Auth::Wpa, password.expose(), false),
            ))),
            _ => Err("NetworkManager does not keep this hotspot's password.".to_owned()),
        }
    }

    /// The text of the join code of a saved network (by its profile path): `Ok(None)` for a network a code cannot
    /// describe (enterprise, enhanced open); an error sentence when the password cannot be read.
    pub async fn saved_join_code(&self, path: &str) -> Result<Option<String>, String> {
        let Some(nm) = self.manager() else {
            return Ok(None);
        };
        let Some(connection) = nm.connection(path) else {
            return Ok(None);
        };
        let settings = &connection.settings;
        let security = WifiSecurity::from_settings(settings);
        let ssid = String::from_utf8_lossy(&settings.ssid().unwrap_or_default()).into_owned();
        let hidden = settings
            .get_bool("802-11-wireless", "hidden")
            .unwrap_or(false);
        let (auth, key) = match security {
            WifiSecurity::Open => {
                return Ok(Some(qr::wifi_payload(&ssid, qr::Auth::Open, "", hidden)));
            }
            WifiSecurity::Wpa2Psk | WifiSecurity::WpaPsk => (qr::Auth::Wpa, "psk"),
            WifiSecurity::Sae => (qr::Auth::Sae, "psk"),
            WifiSecurity::StaticWep => (qr::Auth::Wep, "wep-key0"),
            _ => return Ok(None),
        };
        let secrets = nm
            .connection_secrets(path, "802-11-wireless-security")
            .await
            .map_err(|error| describe(&error))?;
        match secrets.get_secret("802-11-wireless-security", key) {
            Some(secret) if !secret.is_empty() => {
                Ok(Some(qr::wifi_payload(&ssid, auth, secret.expose(), hidden)))
            }
            _ => Err("NetworkManager does not keep this network's password.".to_owned()),
        }
    }

    /// What NetworkManager's `IP4Config` and `IP6Config` objects of a device add to the model (best effort).
    pub async fn device_config(&self, device: &str) -> DeviceConfig {
        let Some(bus) = self.bus() else {
            return DeviceConfig::default();
        };
        read_device_config(&bus, device).await
    }
}

/// `Device.Reapply` with the settings of the profile as they are now (empty settings, version 0, flags 0), what
/// `nmcli device reapply` does. Best effort: a refusal only means the new ranking waits for the next activation.
async fn reapply(bus: &Bus, device: &str) {
    let settings: std::collections::HashMap<String, std::collections::HashMap<String, OwnedValue>> =
        std::collections::HashMap::new();
    let result = bus
        .call(
            NM_NAME,
            device,
            "org.freedesktop.NetworkManager.Device",
            "Reapply",
            &(settings, 0u64, 0u32),
        )
        .await;
    if let Err(error) = result {
        log::debug!("settings: network: reapply {device}: {error}");
    }
}

/// The parts of a device's IP configuration the model leaves out.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DeviceConfig {
    /// The IPv6 addresses (`address/prefix`).
    pub ip6: Vec<String>,
    /// The name servers: the IPv4 ones, then the IPv6 ones.
    pub dns: Vec<String>,
}

impl PageState for NetworkState {
    fn create(page: &Rc<PageContext>) -> Rc<NetworkState> {
        let state = NetworkState::new(page.services.clone(), ui_of(page));
        state.start();
        state
    }
}

/// The text of a hotspot password field's prompt, shared by the dialogs.
async fn ask_password(ui: &dyn Ui, name: &str, again: bool) -> Option<Secret> {
    let spec = PromptSpec {
        title: format!("Connect to {name}"),
        text: if again {
            "The network did not accept the saved password. Enter it again.".to_owned()
        } else {
            "Enter the network's password.".to_owned()
        },
        fields: vec![PromptField {
            label: "Password".to_owned(),
            initial: String::new(),
            placeholder: String::new(),
            secret: true,
        }],
        accept: "Connect".to_owned(),
    };
    let answers = prompt_async(ui, spec).await?;
    answers.into_iter().find_map(|answer| match answer {
        PromptValue::Secret(secret) if !secret.is_empty() => Some(secret),
        _ => None,
    })
}

/// Whether a channel is one of a band (`bg`: 2.4 GHz, channels 1 to 14; `a`: 5 GHz, 32 to 196).
pub fn channel_fits(band: &str, channel: u32) -> bool {
    match band {
        "bg" => (1..=14).contains(&channel),
        "a" => (32..=196).contains(&channel),
        _ => false,
    }
}

/// A password for a hotspot that was open.
async fn ask_new_password(ui: &dyn Ui) -> Option<Secret> {
    let spec = PromptSpec {
        title: "Protect the hotspot".to_owned(),
        text: "Enter a password of at least 8 characters.".to_owned(),
        fields: vec![PromptField {
            label: "Password".to_owned(),
            initial: String::new(),
            placeholder: String::new(),
            secret: true,
        }],
        accept: "Protect".to_owned(),
    };
    let answers = prompt_async(ui, spec).await?;
    answers.into_iter().find_map(|answer| match answer {
        PromptValue::Secret(secret) if !secret.is_empty() => Some(secret),
        _ => None,
    })
}

/// Adds the profile of an enterprise network and activates it on the Wi-Fi device.
async fn add_enterprise(
    nm: &NetworkManager,
    device: &str,
    request: &EnterpriseRequest,
    hidden: bool,
) -> Result<(), hypertk_svc_network::Error> {
    let settings = enterprise_settings(request, hidden);
    let path = nm.add_connection(&settings).await?;
    nm.activate_connection(&path, Some(device), None).await?;
    Ok(())
}

/// A path as the user typed it: `~/` is the home directory.
pub fn expand_home(text: &str, home: Option<&Path>) -> PathBuf {
    match (text.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(text),
    }
}

/// Reads a WireGuard file and adds its profile; returns the profile's name, or a sentence that says what is wrong.
async fn import_profile(
    nm: &NetworkManager,
    file: &str,
    name: &str,
    home: Option<&Path>,
) -> Result<String, String> {
    let file = file.trim();
    if file.is_empty() {
        return Err("Enter the path of the configuration file.".to_owned());
    }
    let path = expand_home(file, home);
    let text = std::fs::read_to_string(&path)
        .map(Secret::new)
        .map_err(|error| format!("{}: {}", path.display(), describe(&error)))?;
    let name = match name.trim() {
        "" => path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default(),
        name => name.to_owned(),
    };
    let settings =
        wireguard::import_settings(text.expose(), &name).map_err(|error| error.to_string())?;
    let taken = nm.connections().into_iter().any(|connection| {
        connection.settings.connection_type().as_deref() == Some("wireguard")
            && (connection.settings.interface_name().as_deref() == Some(name.as_str())
                || connection.id() == name)
    });
    if taken {
        return Err(format!("A VPN named “{name}” exists already."));
    }
    nm.add_connection(&settings)
        .await
        .map_err(|error| describe(&error))?;
    Ok(name)
}

const NM_NAME: &str = "org.freedesktop.NetworkManager";

/// A property of a NetworkManager object.
async fn property(bus: &Bus, path: &str, interface: &str, name: &str) -> Option<OwnedValue> {
    let properties = zbus::fdo::PropertiesProxy::builder(bus.connection())
        .destination(NM_NAME)
        .ok()?
        .path(path.to_owned())
        .ok()?
        .build()
        .await
        .ok()?;
    let interface = zbus::names::InterfaceName::try_from(interface.to_owned()).ok()?;
    properties.get(interface, name).await.ok()
}

/// The object a device's `Ip4Config` or `Ip6Config` names (`None` for `/`).
async fn config_path(bus: &Bus, device: &str, which: &str) -> Option<String> {
    let value = property(bus, device, "org.freedesktop.NetworkManager.Device", which).await?;
    let path = hypertk_dbus::zvariant::OwnedObjectPath::try_from(value).ok()?;
    (path.as_str() != "/").then(|| path.as_str().to_owned())
}

/// The `address` (and `prefix`) entries of an `a{sv}` list property.
fn address_entries(value: OwnedValue, with_prefix: bool) -> Vec<String> {
    let entries: Vec<std::collections::HashMap<String, OwnedValue>> =
        value.try_into().unwrap_or_default();
    entries
        .into_iter()
        .filter_map(|mut entry| {
            let address = String::try_from(entry.remove("address")?).ok()?;
            if !with_prefix {
                return Some(address);
            }
            let prefix = entry.remove("prefix").and_then(|p| u32::try_from(p).ok());
            Some(match prefix {
                Some(prefix) => format!("{address}/{prefix}"),
                None => address,
            })
        })
        .collect()
}

async fn read_device_config(bus: &Bus, device: &str) -> DeviceConfig {
    let mut config = DeviceConfig::default();
    if let Some(path) = config_path(bus, device, "Ip4Config").await
        && let Some(value) = property(
            bus,
            &path,
            "org.freedesktop.NetworkManager.IP4Config",
            "NameserverData",
        )
        .await
    {
        config.dns = address_entries(value, false);
    }
    if let Some(path) = config_path(bus, device, "Ip6Config").await
        && let Some(value) = property(
            bus,
            &path,
            "org.freedesktop.NetworkManager.IP6Config",
            "AddressData",
        )
        .await
    {
        config.ip6 = address_entries(value, true);
    }
    if let Some(path) = config_path(bus, device, "Ip6Config").await
        && let Some(value) = property(
            bus,
            &path,
            "org.freedesktop.NetworkManager.IP6Config",
            "Nameservers",
        )
        .await
    {
        config.dns.extend(ipv6_nameservers(value));
    }
    config
}

/// The addresses of IP6Config's `Nameservers` (`aay`, 16 bytes each).
pub fn ipv6_nameservers(value: OwnedValue) -> Vec<String> {
    let list: Vec<Vec<u8>> = value.try_into().unwrap_or_default();
    list.into_iter()
        .filter_map(|bytes| <[u8; 16]>::try_from(bytes).ok())
        .map(|bytes| std::net::Ipv6Addr::from(bytes).to_string())
        .collect()
}

/// The label of a device state.
pub fn state_text(state: DeviceState) -> &'static str {
    match state {
        DeviceState::Activated => "Connected",
        DeviceState::Prepare
        | DeviceState::Config
        | DeviceState::NeedAuth
        | DeviceState::IpConfig
        | DeviceState::IpCheck
        | DeviceState::Secondaries => "Connecting",
        DeviceState::Deactivating => "Disconnecting",
        DeviceState::Failed => "Connection failed",
        DeviceState::Unavailable => "Unavailable",
        DeviceState::Unmanaged => "Not managed",
        DeviceState::Disconnected | DeviceState::Unknown => "Not connected",
    }
}

/// The label of a VPN profile's state.
pub fn vpn_state_text(profile: &VpnProfile) -> &'static str {
    match profile.state {
        ActiveState::Activated => "Connected",
        ActiveState::Activating => "Connecting",
        ActiveState::Deactivating => "Disconnecting",
        _ => "Off",
    }
}

#[cfg(test)]
mod tests;
