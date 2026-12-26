// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Networking (the panel's icons; the Internet and
// Wi-Fi tiles; TileDetails' network list; the hotspot's Wi-Fi device), bound in P2 to NetworkManager over D-Bus through
// hypertk-svc-network (docs/SHELL.md, "Services").
//
// PORT: Quickshell's NetworkDevice and WifiNetwork objects become snapshots (`NetworkDevice`, `WifiNetwork`) in one
// tracked list; their methods (`connect`, `disconnect`, `connectWithPsk`, `scannerEnabled`) are the adapter's, by the
// device's and the network's ids. The profiles, the hotspot and VPN go through the same service in the Core files
// (core/nm_connections.rs, hotspot.rs, vpn_connections.rs), which reach it with `Network::service` and follow
// `Network::revision`.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::rc::{Rc, Weak};

use hyper_shell_logic::shade::shade_layout;
use hypertk::core::EventLoop;
use hypertk::{App, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_network::{NetworkManager, ScanHandle, Subscription};

use crate::services::agents::Secret;

/// How long `connect` waits for NetworkManager to report its state before the Core files decide without it.
pub const SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// `DeviceType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceType {
    Wifi,
    Wired,
    #[default]
    Other,
}

impl DeviceType {
    /// Quickshell's type of a NetworkManager device type (Ethernet is `Wired`).
    fn from_service(kind: hypertk_svc_network::DeviceType) -> DeviceType {
        match kind {
            hypertk_svc_network::DeviceType::Wifi => DeviceType::Wifi,
            hypertk_svc_network::DeviceType::Ethernet => DeviceType::Wired,
            _ => DeviceType::Other,
        }
    }
}

/// `WifiSecurityType`, as NetworkManager's access point flags give it: from hypertk-svc-network's `WifiSecurity`,
/// `Open` → `Open`, `Owe` → `Owe`, `StaticWep` → `Wep`, `WpaPsk` → `WpaPsk`, `Wpa2Psk` → `Wpa2Psk`, `Sae` → `Wpa3Sae`,
/// `Wpa2Eap`/`WpaEap`/`Wpa3SuiteB192`/`DynamicWep`/`Leap` → `Enterprise`, `Unknown` → `Unknown`. The QML tells only
/// `Open` and `Owe` apart (TileDetails: no password asked).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WifiSecurity {
    /// No security.
    Open,
    /// Opportunistic wireless encryption (no password).
    Owe,
    Wep,
    WpaPsk,
    Wpa2Psk,
    Wpa3Sae,
    /// 802.1X (enterprise).
    Enterprise,
    #[default]
    Unknown,
}

impl WifiSecurity {
    /// The mapping of the type's doc comment.
    pub fn from_service(security: hypertk_svc_network::WifiSecurity) -> WifiSecurity {
        use hypertk_svc_network::WifiSecurity as Service;
        match security {
            Service::Open => WifiSecurity::Open,
            Service::Owe => WifiSecurity::Owe,
            Service::StaticWep => WifiSecurity::Wep,
            Service::WpaPsk => WifiSecurity::WpaPsk,
            Service::Wpa2Psk => WifiSecurity::Wpa2Psk,
            Service::Sae => WifiSecurity::Wpa3Sae,
            Service::Wpa2Eap
            | Service::WpaEap
            | Service::Wpa3SuiteB192
            | Service::DynamicWep
            | Service::Leap => WifiSecurity::Enterprise,
            Service::Unknown => WifiSecurity::Unknown,
        }
    }
}

/// A network the Wi-Fi device sees (Quickshell's `WifiNetwork`: one per SSID).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiNetwork {
    /// The network's id for the adapter's methods: the SSID's bytes as lower-case hex (two digits per byte; SSIDs need
    /// not be UTF-8), as NetworkManager groups access points (hypertk-svc-network's `WifiNetwork::ssid`).
    pub id: String,
    /// `name`: the SSID as text.
    pub name: String,
    /// `signalStrength`, 0 to 1 (the strongest access point of the SSID; NetworkManager's `Strength` / 100).
    pub signal_strength: f64,
    /// `connected`: the device's active access point is of this SSID.
    pub connected: bool,
    /// `known`: a saved profile matches it.
    pub known: bool,
    /// `stateChanging`: connecting or disconnecting.
    pub state_changing: bool,
    /// `security`.
    pub security: WifiSecurity,
}

impl WifiNetwork {
    /// As `shadeLayout.sortNetworks` takes it.
    pub fn to_logic(&self) -> shade_layout::Network {
        shade_layout::Network {
            name: Some(self.name.clone()),
            connected: self.connected,
            known: self.known,
            signal_strength: Some(self.signal_strength),
        }
    }

    /// The snapshot of a network of the service.
    fn from_service(network: &hypertk_svc_network::WifiNetwork) -> WifiNetwork {
        WifiNetwork {
            id: ssid_id(&network.ssid),
            name: network.name.clone(),
            signal_strength: network.strength,
            connected: network.connected,
            known: network.known,
            state_changing: network.state_changing,
            security: WifiSecurity::from_service(network.security),
        }
    }
}

/// A network device (Quickshell's `NetworkDevice`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkDevice {
    /// The device's id for the adapter's methods (its D-Bus object path).
    pub id: String,
    /// The interface name (`wlan0`, `enp3s0`).
    pub interface: String,
    /// `type`.
    pub kind: DeviceType,
    /// `connected`: its state is activated.
    pub connected: bool,
    /// `networks` (Wi-Fi devices; empty otherwise), in NetworkManager's order.
    pub networks: Vec<WifiNetwork>,
    /// `scannerEnabled`.
    pub scanner_enabled: bool,
    /// The device can be an access point (`WirelessCapabilities` has AP): what Hotspot.qml read from nmcli's
    /// `WIFI-PROPERTIES.AP`.
    pub ap_capable: bool,
}

/// An SSID as the network's id: its bytes as lower-case hex.
pub fn ssid_id(ssid: &[u8]) -> String {
    ssid.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SSID bytes of a network id (`None` for text that is not an even number of hex digits).
pub fn ssid_of(id: &str) -> Option<Vec<u8>> {
    if !id.len().is_multiple_of(2) || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..id.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&id[at..at + 2], 16).ok())
        .collect()
}

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// Waiting for the system bus (`connect`), or it failed: requests are dropped.
    Pending,
    /// NetworkManager (as it comes and goes): the service, its subscription and the scans the shell holds.
    Service {
        service: NetworkManager,
        _subscription: Subscription,
        scans: HashMap<String, ScanHandle>,
    },
}

/// The shell's view of NetworkManager. Without NetworkManager (or headless): no devices, Wi-Fi off, `available`
/// false; the Core files then use the nmcli fallback (docs/SHELL.md, "Native replacements").
pub struct Network {
    /// `Networking.devices` has a device of type Wifi (P1's panel).
    pub wifi_present: Prop<bool>,
    /// That device's connected network's `signalStrength` (0 to 1); `None` while it is connected to none (P1's panel).
    pub wifi_strength: Prop<Option<f64>>,
    /// A device of type Wired is connected (P1's panel).
    pub wired_connected: Prop<bool>,
    /// NetworkManager answers on the system bus.
    pub available: Prop<bool>,
    /// `Networking.devices`, in NetworkManager's order; the three props above follow it.
    pub devices: Prop<Vec<NetworkDevice>>,
    /// `Networking.wifiEnabled` (NetworkManager's `WirelessEnabled`).
    pub wifi_enabled: Prop<bool>,
    /// Whether NetworkManager's presence is known (headless: at once; `connect`: once the service reported it, or the
    /// system bus or NetworkManager's name had no answer, or after `SETTLE_TIMEOUT`): until then the Core files neither
    /// read NetworkManager nor fall back to nmcli (p2-core's addition).
    pub settled: Prop<bool>,
    /// Counts NetworkManager's changes (profiles, active connections, devices, access points): the Core files read the
    /// service again when it moves (p2-core's addition for core/nm_connections.rs and hotspot.rs).
    pub revision: Prop<u64>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
}

impl Network {
    /// Bound to NetworkManager on the system bus (hypertk-svc-network), following it as it comes and goes.
    pub fn connect(app: &App) -> Rc<Network> {
        let network = Network::with_backend(Backend::Pending);
        let weak = Rc::downgrade(&network);
        app.event_loop()
            .spawn_local(async move {
                let settle = |weak: &Weak<Network>| {
                    if let Some(network) = weak.upgrade() {
                        network.settled.set(true);
                    }
                };
                let bus = match Bus::system().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("network: the system bus: {error}");
                        settle(&weak);
                        return;
                    }
                };
                match NetworkManager::new(&bus) {
                    Ok(service) => {
                        if let Some(network) = weak.upgrade() {
                            Network::bind(&network, service);
                        }
                    }
                    Err(error) => {
                        log::warn!("network: {error}");
                        settle(&weak);
                        return;
                    }
                }
                // NetworkManager is not on the bus: the Core files fall back to nmcli until it comes.
                match crate::services::name_has_owner(
                    &bus,
                    hypertk_svc_network::manager::NM_BUS_NAME,
                )
                .await
                {
                    Ok(true) => {}
                    Ok(false) | Err(_) => settle(&weak),
                }
                hypertk::core::sleep(SETTLE_TIMEOUT).await;
                settle(&weak);
            })
            .detach();
        network
    }

    /// Without backend (P1, tests): no devices and no wired connection; tests set the props and read `recorded`.
    pub fn headless() -> Rc<Network> {
        Network::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<Network> {
        Rc::new(Network {
            wifi_present: Prop::new(false),
            wifi_strength: Prop::new(None),
            wired_connected: Prop::new(false),
            available: Prop::new(false),
            devices: Prop::new(Vec::new()),
            wifi_enabled: Prop::new(false),
            revision: Prop::new(0),
            settled: Prop::new(matches!(backend, Backend::Headless)),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
        })
    }

    /// Follows `service` (the service's tests and `connect`).
    pub fn bind(this: &Rc<Network>, service: NetworkManager) {
        let weak: Weak<Network> = Rc::downgrade(this);
        let subscription = service.subscribe(move |change| {
            if let Some(network) = weak.upgrade() {
                if matches!(change, hypertk_svc_network::NetworkChange::Available(false)) {
                    // NetworkManager left: its scans went with it.
                    if let Backend::Service { scans, .. } = &mut *network.backend.borrow_mut() {
                        scans.clear();
                    }
                }
                network.sync();
            }
        });
        *this.backend.borrow_mut() = Backend::Service {
            service,
            _subscription: subscription,
            scans: HashMap::new(),
        };
        this.sync();
    }

    /// The service's state into the props.
    fn sync(&self) {
        let (devices, available, wifi_enabled) = {
            let backend = self.backend.borrow();
            let Backend::Service { service, scans, .. } = &*backend else {
                return;
            };
            let available = service.is_available();
            let devices: Vec<NetworkDevice> = if available {
                service
                    .devices()
                    .iter()
                    .map(|device| {
                        let kind = DeviceType::from_service(device.device_type);
                        NetworkDevice {
                            id: device.path.clone(),
                            interface: device.interface.clone(),
                            kind,
                            connected: device.is_connected(),
                            networks: if kind == DeviceType::Wifi {
                                service
                                    .wifi_networks(&device.path)
                                    .iter()
                                    .map(WifiNetwork::from_service)
                                    .collect()
                            } else {
                                Vec::new()
                            },
                            scanner_enabled: scans.contains_key(&device.path),
                            ap_capable: device.can_be_access_point(),
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (
                devices,
                available,
                available && service.manager().wireless_enabled,
            )
        };
        let wifi = devices
            .iter()
            .find(|device| device.kind == DeviceType::Wifi);
        let wifi_present = wifi.is_some();
        let wifi_strength = wifi.and_then(|device| {
            device
                .networks
                .iter()
                .find(|network| network.connected)
                .map(|network| network.signal_strength)
        });
        let wired_connected = devices
            .iter()
            .any(|device| device.kind == DeviceType::Wired && device.connected);
        hypertk::batch(|| {
            if available {
                self.settled.set(true);
            }
            self.available.set(available);
            self.wifi_enabled.set(wifi_enabled);
            self.devices.set(devices);
            self.wifi_present.set(wifi_present);
            self.wifi_strength.set(wifi_strength);
            self.wired_connected.set(wired_connected);
            self.revision.update(|revision| *revision += 1);
        });
    }

    /// NetworkManager while it answers on the system bus (the Core files' native path); `None` without it, headless
    /// included.
    pub fn service(&self) -> Option<NetworkManager> {
        match &*self.backend.borrow() {
            Backend::Service { service, .. } if service.is_available() => Some(service.clone()),
            _ => None,
        }
    }

    /// The first device of type Wifi (`devices.find(device => device.type === DeviceType.Wifi)`); tracked.
    pub fn wifi_device(&self) -> Option<NetworkDevice> {
        self.devices.with(|devices| {
            devices
                .iter()
                .find(|device| device.kind == DeviceType::Wifi)
                .cloned()
        })
    }

    /// The first connected device of type Wired; tracked.
    pub fn wired_device(&self) -> Option<NetworkDevice> {
        self.devices.with(|devices| {
            devices
                .iter()
                .find(|device| device.kind == DeviceType::Wired && device.connected)
                .cloned()
        })
    }

    /// The Wi-Fi device's connected network; tracked.
    pub fn wifi_network(&self) -> Option<WifiNetwork> {
        self.wifi_device().and_then(|device| {
            device
                .networks
                .into_iter()
                .find(|network| network.connected)
        })
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// Runs a request of the service on the loop; its failure is logged.
    fn call<F>(&self, request: impl FnOnce(NetworkManager) -> F)
    where
        F: Future<Output = Result<(), hypertk_svc_network::Error>> + 'static,
    {
        let Some(service) = self.service() else {
            log::debug!("network: NetworkManager is not available");
            return;
        };
        spawn_logged("network", request(service));
    }

    /// `Networking.wifiEnabled = on`. Headless: records `wifi-enabled <on>`.
    pub fn set_wifi_enabled(&self, on: bool) {
        if self.record(|| format!("wifi-enabled {on}")) {
            return;
        }
        self.call(move |service| async move { service.set_wireless_enabled(on).await });
    }

    /// `device.scannerEnabled = on`: scans while on (NetworkManager's `RequestScan`, repeated as Quickshell does).
    /// Headless: records `scanner <device> <on>`.
    pub fn set_scanner_enabled(&self, device: &str, on: bool) {
        if self.record(|| format!("scanner {device} {on}")) {
            return;
        }
        let changed = {
            let mut backend = self.backend.borrow_mut();
            let Backend::Service { service, scans, .. } = &mut *backend else {
                return;
            };
            if on {
                if scans.contains_key(device) || !service.is_available() {
                    false
                } else {
                    match service.start_scanning(device) {
                        Ok(handle) => {
                            scans.insert(device.to_owned(), handle);
                            true
                        }
                        Err(error) => {
                            log::warn!("network: {error}");
                            false
                        }
                    }
                }
            } else {
                scans.remove(device).is_some()
            }
        };
        if changed {
            self.sync();
        }
    }

    /// `network.connect()`: activates the saved profile, or a new one for an open network. Headless: records
    /// `connect <device> <network>`.
    pub fn connect_network(&self, device: &str, network: &str) {
        if self.record(|| format!("connect {device} {network}")) {
            return;
        }
        let Some(ssid) = ssid_of(network) else {
            log::warn!("network: {network:?} is not a network id");
            return;
        };
        let device = device.to_owned();
        self.call(move |service| async move {
            service.connect_wifi(&device, &ssid, None).await.map(drop)
        });
    }

    /// `network.connectWithPsk(psk)`: a new profile with the passphrase (WPA personal). The passphrase goes to
    /// NetworkManager only. Headless: records `connect-psk <device> <network>`.
    pub fn connect_network_with_psk(&self, device: &str, network: &str, psk: Secret) {
        if self.record(|| format!("connect-psk {device} {network}")) {
            return;
        }
        let Some(ssid) = ssid_of(network) else {
            log::warn!("network: {network:?} is not a network id");
            return;
        };
        let device = device.to_owned();
        self.call(move |service| async move {
            let result = service.connect_wifi(&device, &ssid, Some(&psk)).await;
            drop(psk);
            result.map(drop)
        });
    }

    /// `network.disconnect()`. Headless: records `disconnect <device> <network>`.
    pub fn disconnect_network(&self, device: &str, network: &str) {
        if self.record(|| format!("disconnect {device} {network}")) {
            return;
        }
        let Some(ssid) = ssid_of(network) else {
            log::warn!("network: {network:?} is not a network id");
            return;
        };
        let device = device.to_owned();
        self.call(move |service| async move { service.disconnect_wifi(&device, &ssid).await });
    }

    /// Headless: the requests made, one line each, oldest first (taken: a second call returns only newer ones).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

/// Runs `future` on the thread's loop and logs its failure as `{adapter}: {error}` (docs/SHELL.md section 32).
pub(crate) fn spawn_logged<E: std::fmt::Display>(
    adapter: &'static str,
    future: impl Future<Output = Result<(), E>> + 'static,
) {
    match EventLoop::current() {
        Some(event_loop) => event_loop
            .spawn_local(async move {
                if let Err(error) = future.await {
                    log::warn!("{adapter}: {error}");
                }
            })
            .detach(),
        None => log::warn!("{adapter}: no event loop on this thread"),
    }
}

#[cfg(test)]
pub(crate) mod tests;
