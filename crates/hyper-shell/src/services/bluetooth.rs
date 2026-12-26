// hyper-shell, no QML counterpart: what the shell reads from Quickshell.Bluetooth (`defaultAdapter` with `enabled`,
// `discovering` and its `devices`; a device's `name`, `icon`, `connected`, `paired`, `bonded`, `pairing`, `state`,
// `batteryAvailable`, `battery`, `connect()`, `disconnect()`, `pair()`), bound in P2 to BlueZ through
// hypertk-svc-bluetooth (docs/SHELL.md, "Services"). The pairing agent is in services/agents.rs.
//
// PORT: adapters and devices are snapshots in tracked props; the methods are the adapter's, by the device's id.
//
// Owner: p2-core.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hyper_shell_logic::shade::shade_layout;
use hypertk::{App, Prop};
use hypertk_dbus::Bus;
use hypertk_svc_bluetooth::{DeviceState, Subscription};

use crate::services::network::spawn_logged;

/// `BluetoothDeviceState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BluetoothDeviceState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Disconnecting,
}

impl BluetoothDeviceState {
    fn from_service(state: DeviceState) -> BluetoothDeviceState {
        match state {
            DeviceState::Disconnected => BluetoothDeviceState::Disconnected,
            DeviceState::Connecting => BluetoothDeviceState::Connecting,
            DeviceState::Connected => BluetoothDeviceState::Connected,
            DeviceState::Disconnecting => BluetoothDeviceState::Disconnecting,
        }
    }
}

/// A device of the default adapter (Quickshell's `BluetoothDevice`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BluetoothDevice {
    /// The device's id for the adapter's methods (its D-Bus object path).
    pub id: String,
    /// `address`.
    pub address: String,
    /// `name` (BlueZ's `Alias`).
    pub name: String,
    /// `icon` (BlueZ's `Icon`, a freedesktop name; "" for none).
    pub icon: String,
    pub connected: bool,
    pub paired: bool,
    pub bonded: bool,
    pub trusted: bool,
    /// `pairing`: a pairing started here is under way.
    pub pairing: bool,
    pub state: BluetoothDeviceState,
    /// `batteryAvailable` (`org.bluez.Battery1` present).
    pub battery_available: bool,
    /// `battery`, 0 to 1 (`Percentage` / 100).
    pub battery: f64,
}

impl BluetoothDevice {
    /// As `shadeLayout.sortDevices` takes it: Quickshell's device with its `paired` (BlueZ's `Paired`; `sortDevices`
    /// reads only `paired`, while TileDetails' `statusOf` and `activate` read `paired || bonded` themselves).
    pub fn to_logic(&self) -> shade_layout::Device {
        shade_layout::Device {
            name: Some(self.name.clone()),
            connected: self.connected,
            paired: self.paired,
        }
    }

    /// The snapshot of a device of the service.
    fn from_service(device: &hypertk_svc_bluetooth::BluetoothDevice) -> BluetoothDevice {
        BluetoothDevice {
            id: device.path.clone(),
            address: device.address.clone(),
            name: device.alias.clone(),
            icon: device.icon.clone().unwrap_or_default(),
            connected: device.connected,
            paired: device.paired,
            bonded: device.bonded,
            trusted: device.trusted,
            pairing: device.pairing,
            state: BluetoothDeviceState::from_service(device.state),
            battery_available: device.battery_percentage.is_some(),
            battery: device.battery().unwrap_or(0.0),
        }
    }
}

/// The default adapter (Quickshell's `BluetoothAdapter`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BluetoothAdapter {
    /// Its D-Bus object path.
    pub id: String,
    /// `name` (`Alias`).
    pub name: String,
    /// `enabled` (`Powered`).
    pub enabled: bool,
    /// `discovering`.
    pub discovering: bool,
}

/// What the adapter is bound to.
enum Backend {
    /// Tests: requests are recorded.
    Headless,
    /// Waiting for the system bus, or it failed.
    Pending,
    /// BlueZ, as it comes and goes.
    Service {
        service: hypertk_svc_bluetooth::Bluetooth,
        _subscription: Subscription,
    },
}

/// Bluetooth of the machine. Without BlueZ, without an adapter (or headless): `adapter` is `None`, no devices.
pub struct Bluetooth {
    /// `Bluetooth.defaultAdapter`: the first adapter, in BlueZ's order.
    pub adapter: Prop<Option<BluetoothAdapter>>,
    /// `defaultAdapter.devices`, in BlueZ's order.
    pub devices: Prop<Vec<BluetoothDevice>>,
    recorded: RefCell<Vec<String>>,
    backend: RefCell<Backend>,
}

impl Bluetooth {
    /// Bound to BlueZ on the system bus (hypertk-svc-bluetooth), following it as it comes and goes.
    pub fn connect(app: &App) -> Rc<Bluetooth> {
        let bluetooth = Bluetooth::with_backend(Backend::Pending);
        let weak = Rc::downgrade(&bluetooth);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::system().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("bluetooth: the system bus: {error}");
                        return;
                    }
                };
                match hypertk_svc_bluetooth::Bluetooth::new(&bus) {
                    Ok(service) => {
                        if let Some(bluetooth) = weak.upgrade() {
                            Bluetooth::bind(&bluetooth, service);
                        }
                    }
                    Err(error) => log::warn!("bluetooth: {error}"),
                }
            })
            .detach();
        bluetooth
    }

    /// Without backend: tests set the props and read `recorded`.
    pub fn headless() -> Rc<Bluetooth> {
        Bluetooth::with_backend(Backend::Headless)
    }

    fn with_backend(backend: Backend) -> Rc<Bluetooth> {
        Rc::new(Bluetooth {
            adapter: Prop::new(None),
            devices: Prop::new(Vec::new()),
            recorded: RefCell::new(Vec::new()),
            backend: RefCell::new(backend),
        })
    }

    /// Follows `service` (tests and `connect`).
    pub fn bind(this: &Rc<Bluetooth>, service: hypertk_svc_bluetooth::Bluetooth) {
        let weak: Weak<Bluetooth> = Rc::downgrade(this);
        let subscription = service.subscribe(move |_change| {
            if let Some(bluetooth) = weak.upgrade() {
                bluetooth.sync();
            }
        });
        *this.backend.borrow_mut() = Backend::Service {
            service,
            _subscription: subscription,
        };
        this.sync();
    }

    /// The service's state into the props.
    fn sync(&self) {
        let (adapter, devices) = {
            let backend = self.backend.borrow();
            let Backend::Service { service, .. } = &*backend else {
                return;
            };
            match service.default_adapter().filter(|_| service.is_available()) {
                Some(adapter) => (
                    Some(BluetoothAdapter {
                        id: adapter.path.clone(),
                        name: adapter.alias.clone(),
                        enabled: adapter.powered,
                        discovering: adapter.discovering,
                    }),
                    service
                        .adapter_devices(&adapter.path)
                        .iter()
                        .map(BluetoothDevice::from_service)
                        .collect(),
                ),
                None => (None, Vec::new()),
            }
        };
        hypertk::batch(|| {
            self.adapter.set(adapter);
            self.devices.set(devices);
        });
    }

    /// The service (BlueZ on the system bus) when bound.
    fn service(&self) -> Option<hypertk_svc_bluetooth::Bluetooth> {
        match &*self.backend.borrow() {
            Backend::Service { service, .. } => Some(service.clone()),
            _ => None,
        }
    }

    /// Records a request of a headless adapter; `false` when the adapter has a backend.
    fn record(&self, line: impl FnOnce() -> String) -> bool {
        if matches!(*self.backend.borrow(), Backend::Headless) {
            self.recorded.borrow_mut().push(line());
            return true;
        }
        false
    }

    /// The default adapter's path and the service.
    fn with_adapter(&self) -> Option<(hypertk_svc_bluetooth::Bluetooth, String)> {
        let service = self.service()?;
        let adapter = self.adapter.get_untracked()?;
        Some((service, adapter.id))
    }

    /// `adapter.enabled = on`. Headless: records `enabled <on>`.
    pub fn set_enabled(&self, on: bool) {
        if self.record(|| format!("enabled {on}")) {
            return;
        }
        if let Some((service, adapter)) = self.with_adapter() {
            spawn_logged("bluetooth", async move {
                service.set_powered(&adapter, on).await
            });
        }
    }

    /// `adapter.discovering = on` (`StartDiscovery`/`StopDiscovery`). Headless: records `discovering <on>`.
    pub fn set_discovering(&self, on: bool) {
        if self.record(|| format!("discovering {on}")) {
            return;
        }
        if let Some((service, adapter)) = self.with_adapter() {
            spawn_logged("bluetooth", async move {
                if on {
                    service.start_discovery(&adapter).await
                } else {
                    service.stop_discovery(&adapter).await
                }
            });
        }
    }

    /// `device.connect()`. Headless: records `connect <id>`.
    pub fn connect_device(&self, device: &str) {
        if self.record(|| format!("connect {device}")) {
            return;
        }
        if let Some(service) = self.service() {
            let device = device.to_owned();
            spawn_logged("bluetooth", async move { service.connect(&device).await });
        }
    }

    /// `device.disconnect()`. Headless: records `disconnect <id>`.
    pub fn disconnect_device(&self, device: &str) {
        if self.record(|| format!("disconnect {device}")) {
            return;
        }
        if let Some(service) = self.service() {
            let device = device.to_owned();
            spawn_logged(
                "bluetooth",
                async move { service.disconnect(&device).await },
            );
        }
    }

    /// `device.pair()` (questions go to the pairing agent, then the device is trusted and connected as Quickshell
    /// does). Headless: records `pair <id>`.
    pub fn pair_device(&self, device: &str) {
        if self.record(|| format!("pair {device}")) {
            return;
        }
        if let Some(service) = self.service() {
            let device = device.to_owned();
            spawn_logged("bluetooth", async move {
                service.pair(&device).await?;
                service.set_trusted(&device, true).await?;
                service.connect(&device).await
            });
        }
    }

    /// Headless: the requests made, one line each, oldest first (taken).
    #[allow(
        dead_code,
        reason = "the headless adapters and requests serve the unit tests (docs/SHELL.md section 22)"
    )]
    pub fn recorded(&self) -> Vec<String> {
        std::mem::take(&mut *self.recorded.borrow_mut())
    }
}

#[cfg(test)]
mod tests;
