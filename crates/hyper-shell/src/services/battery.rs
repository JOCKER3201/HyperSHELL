// hyper-shell, no QML counterpart: what the panel reads from Quickshell.Services.UPower's `displayDevice`
// (`percentage`, `state`, `isLaptopBattery`), bound to hypertk-svc-system's UPower (docs/SHELL.md, "Services").
//
// PORT: Quickshell's semantics (docs/SHELL.md, "Services"): the display device's `Percentage` / 100, its `State`, and
// `isLaptopBattery` = `Type == Battery && PowerSupply`; without UPower (or without a display device) no laptop battery,
// 0 %, unknown, as the QML panel shows on a machine without one.
//
// Owner: p2-core (shell-core in P1).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::Prop;
use hypertk_svc_system::upower::{DeviceState, PowerDevice, UPower};
use hypertk_svc_system::{Bus, Subscription};

/// `UPowerDeviceState` (UPower's `State` property: 0 unknown, 1 charging, 2 discharging, 3 empty, 4 fully charged,
/// 5 pending charge, 6 pending discharge).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatteryState {
    #[default]
    Unknown,
    Charging,
    Discharging,
    Empty,
    FullyCharged,
    PendingCharge,
    PendingDischarge,
}

impl From<DeviceState> for BatteryState {
    fn from(state: DeviceState) -> BatteryState {
        match state {
            DeviceState::Unknown => BatteryState::Unknown,
            DeviceState::Charging => BatteryState::Charging,
            DeviceState::Discharging => BatteryState::Discharging,
            DeviceState::Empty => BatteryState::Empty,
            DeviceState::FullyCharged => BatteryState::FullyCharged,
            DeviceState::PendingCharge => BatteryState::PendingCharge,
            DeviceState::PendingDischarge => BatteryState::PendingDischarge,
        }
    }
}

/// `UPower.displayDevice` as props. Without UPower (or headless): not a laptop battery, 0 %, unknown.
pub struct Battery {
    /// `percentage`, from 0 to 1 (UPower's `Percentage` / 100, as Quickshell gives it).
    pub percentage: Prop<f64>,
    /// `state`.
    pub state: Prop<BatteryState>,
    /// `isLaptopBattery`: Quickshell's `type == Battery && powerSupply` (UPower's `Type` 2 and `PowerSupply` true).
    pub is_laptop_battery: Prop<bool>,
    /// UPower and its subscription, once the system bus answered.
    service: RefCell<Option<(UPower, Subscription)>>,
}

impl Battery {
    /// Bound to UPower's display device on the system bus (hypertk-svc-system's `UPower`), once the bus answers;
    /// until then, and without a system bus or UPower (a warning is logged), the headless values.
    pub fn connect(app: &hypertk::App) -> Rc<Battery> {
        let battery = Battery::headless();
        let weak = Rc::downgrade(&battery);
        app.event_loop()
            .spawn_local(async move {
                let bus = match Bus::system().await {
                    Ok(bus) => bus,
                    Err(error) => {
                        log::warn!("battery: the system bus: {error}");
                        return;
                    }
                };
                match UPower::new(&bus) {
                    Ok(upower) => {
                        if let Some(battery) = weak.upgrade() {
                            Battery::bind(&battery, upower);
                        }
                    }
                    Err(error) => log::warn!("battery: UPower: {error}"),
                }
            })
            .detach();
        battery
    }

    /// Follows UPower's display device.
    fn bind(this: &Rc<Battery>, upower: UPower) {
        let weak: Weak<Battery> = Rc::downgrade(this);
        let reader = upower.clone();
        let subscription = upower.subscribe(move |_change| {
            if let Some(battery) = weak.upgrade() {
                battery.show(
                    reader
                        .display_device()
                        .filter(|_| reader.is_available())
                        .as_ref(),
                );
            }
        });
        let device = upower.display_device().filter(|_| upower.is_available());
        *this.service.borrow_mut() = Some((upower, subscription));
        this.show(device.as_ref());
    }

    /// The props of a display device (none: no battery).
    fn show(&self, device: Option<&PowerDevice>) {
        hypertk::batch(|| match device {
            Some(device) => {
                self.percentage.set(device.fraction());
                self.state.set(BatteryState::from(device.state()));
                self.is_laptop_battery.set(device.is_laptop_battery());
            }
            None => {
                self.percentage.set(0.0);
                self.state.set(BatteryState::Unknown);
                self.is_laptop_battery.set(false);
            }
        });
    }

    /// Without backend.
    pub fn headless() -> Rc<Battery> {
        Rc::new(Battery {
            percentage: Prop::new(0.0),
            state: Prop::new(BatteryState::Unknown),
            is_laptop_battery: Prop::new(false),
            service: RefCell::new(None),
        })
    }
}

#[cfg(test)]
mod tests {
    use hypertk_svc_system::upower::DeviceState;

    use super::BatteryState;

    #[test]
    fn upower_states_map_in_order() {
        // UPower's org.freedesktop.UPower.Device State: 0 Unknown, 1 Charging, 2 Discharging, 3 Empty,
        // 4 Fully charged, 5 Pending charge, 6 Pending discharge (and anything else unknown).
        let states: Vec<BatteryState> = (0..=7)
            .map(|state| BatteryState::from(DeviceState::from_raw(state)))
            .collect();
        assert_eq!(
            states,
            [
                BatteryState::Unknown,
                BatteryState::Charging,
                BatteryState::Discharging,
                BatteryState::Empty,
                BatteryState::FullyCharged,
                BatteryState::PendingCharge,
                BatteryState::PendingDischarge,
                BatteryState::Unknown,
            ]
        );
    }

    #[test]
    fn without_a_display_device_there_is_no_battery() {
        let battery = super::Battery::headless();
        battery.percentage.set(0.5);
        battery.is_laptop_battery.set(true);
        battery.show(None);
        assert_eq!(battery.percentage.get(), 0.0);
        assert!(!battery.is_laptop_battery.get());
        assert_eq!(battery.state.get(), BatteryState::Unknown);
    }
}
