// Ported from DankMaterialShell (MIT):
//   quickshell/Modules/Settings/PowerSleepTab.qml (the sleep and power-mode rows) and
//   quickshell/Modules/Settings/BatteryTab.qml (the battery facts)
// See LICENSES/MIT-DankMaterialShell.txt.
//
// PORT: GNOME Settings' Power panel on this system (docs/SETTINGS.md section 5.8), with the lock: the battery from
// UPower, the power mode from power-profiles-daemon, the idle policy's keys (the blank-screen, dimming, suspend and
// lock delays, the one place for all of them), and the power button's action, shown from elogind's configuration
// (read-only: it needs administrator rights).
//
// Owner: settings-devices.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use hypertk::dconf::Variant;
use hypertk::{Memo, Prop};
use hypertk_dbus::PropertyCache;
use hypertk_svc_system::{
    DeviceKind, DeviceState, PowerDevice, PowerProfiles, PowerProfilesChange, Profile,
    Subscription, UPower, UPowerChange,
};

use super::durations;
use super::ui;
use crate::controls::{Control, ControlKind, Unit};
use crate::data::{BoundValue, KeyInfo, KeyKind, KeyRef, PropSource, StoreError, WriteFn};
use crate::page::{Availability, Condition, PageContext, PageSpec, RowSpec, SectionSpec};
use crate::services::Services;

/// The page's id (a single-page category).
pub const PAGE_ID: &str = "power";

/// The idle policy's keys this page edits.
pub mod keys {
    pub const IDLE_ENABLED: &str = "/org/hyperde/shell/idle/enabled";
    pub const HONOR_INHIBITORS: &str = "/org/hyperde/shell/idle/honor-inhibitors";
    pub const DIM_AC: &str = "/org/hyperde/shell/idle/dim-ac";
    pub const DIM_BATTERY: &str = "/org/hyperde/shell/idle/dim-battery";
    pub const DIM_LEVEL: &str = "/org/hyperde/shell/idle/dim-level";
    pub const FADE_SECONDS: &str = "/org/hyperde/shell/idle/fade-seconds";
    pub const LOCK_AC: &str = "/org/hyperde/shell/idle/lock-ac";
    pub const LOCK_BATTERY: &str = "/org/hyperde/shell/idle/lock-battery";
    pub const LOCK_BEFORE_SUSPEND: &str = "/org/hyperde/shell/idle/lock-before-suspend";
    pub const LOCKED_DISPLAYS_OFF: &str = "/org/hyperde/shell/idle/locked-displays-off";
    pub const DISPLAYS_OFF_AC: &str = "/org/hyperde/shell/idle/displays-off-ac";
    pub const DISPLAYS_OFF_BATTERY: &str = "/org/hyperde/shell/idle/displays-off-battery";
    pub const SUSPEND_AC: &str = "/org/hyperde/shell/idle/suspend-ac";
    pub const SUSPEND_BATTERY: &str = "/org/hyperde/shell/idle/suspend-battery";
    pub const SUSPEND_ACTION_AC: &str = "/org/hyperde/shell/idle/suspend-action-ac";
    pub const SUSPEND_ACTION_BATTERY: &str = "/org/hyperde/shell/idle/suspend-action-battery";
    pub const SHOW_BATTERY_PERCENTAGE: &str =
        "/org/gnome/desktop/interface/show-battery-percentage";
}

/// Why Show battery percentage cannot be switched here.
pub const NO_BATTERY_NUMBER: &str = "The shell's panel draws the battery as an icon without a number, so this setting would do nothing; the charge is shown above.";

/// The reason under the power button.
pub const POWER_BUTTON_REASON: &str =
    "Set by the system (elogind); changing it needs administrator rights.";

/// The choices of the power button: HyperWM suspends the device with the key and wakes the displays when one is off
/// (`auto` on a laptop, tablet, convertible or phone, `suspend` everywhere), or leaves the key to elogind.
const POWER_BUTTON_LABELS: [(&str, &str); 3] = [
    ("auto", "Automatic: suspend and wake on laptops and tablets"),
    ("suspend", "Suspend and wake"),
    ("logind", "As the system says (elogind)"),
];

/// elogind's configuration file and drop-in directory under the services' root.
pub const LOGIND_CONF: &str = "/etc/elogind/logind.conf";
/// elogind's drop-in directory.
pub const LOGIND_CONF_D: &str = "/etc/elogind/logind.conf.d";

/// How a battery charges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeState {
    /// No answer.
    Unknown,
    /// Taking power.
    Charging,
    /// Giving power.
    Discharging,
    /// Flat.
    Empty,
    /// Full.
    Full,
    /// Waiting to charge.
    PendingCharge,
    /// Waiting to discharge.
    PendingDischarge,
}

impl From<DeviceState> for ChargeState {
    fn from(state: DeviceState) -> ChargeState {
        match state {
            DeviceState::Unknown => ChargeState::Unknown,
            DeviceState::Charging => ChargeState::Charging,
            DeviceState::Discharging => ChargeState::Discharging,
            DeviceState::Empty => ChargeState::Empty,
            DeviceState::FullyCharged => ChargeState::Full,
            DeviceState::PendingCharge => ChargeState::PendingCharge,
            DeviceState::PendingDischarge => ChargeState::PendingDischarge,
        }
    }
}

/// What UPower says about the battery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    /// 0 to 100.
    pub percentage: f64,
    /// Its state.
    pub state: ChargeState,
    /// Seconds to empty (0: unknown).
    pub to_empty: u64,
    /// Seconds to full (0: unknown).
    pub to_full: u64,
}

/// What UPower says about the battery's health and its charge limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    /// What the full battery holds now against what it held new, in percent (`Capacity`); 0 when UPower does not know.
    pub capacity: f64,
    /// Whether UPower can limit the charge of this battery (`ChargeThresholdSupported`).
    pub limit_supported: bool,
    /// Whether it does now (`ChargeThresholdEnabled`).
    pub limit_enabled: bool,
    /// Where it stops charging, in percent (`ChargeEndThreshold`); `None` when UPower leaves that to the firmware.
    pub limit_end: Option<u32>,
}

/// The interface of UPower's devices (their properties and `EnableChargeThreshold`).
pub const UPOWER_DEVICE: &str = "org.freedesktop.UPower.Device";

/// Why the charge limit cannot be switched without a battery.
pub const NO_BATTERY: &str = "No battery.";

/// Why the charge limit cannot be switched on a battery that cannot be limited.
pub const NO_CHARGE_LIMIT: &str =
    "UPower reports that this battery's charge cannot be limited by software.";

/// The battery's health in words: `91 % of its original capacity`, `Unknown` when UPower has no figure; while the
/// charge is limited, where it stops: `91 % of its original capacity, charging stops at 80 %`.
pub fn health_text(health: &Health) -> String {
    let mut text = if health.capacity > 0.0 {
        format!(
            "{} % of its original capacity",
            super::displays::model::trim_number(health.capacity, 0)
        )
    } else {
        "Unknown".to_owned()
    };
    if health.limit_enabled
        && let Some(end) = health.limit_end
    {
        text.push_str(&format!(", charging stops at {end} %"));
    }
    text
}

/// UPower's `ChargeEndThreshold` as a percentage: it is 0 or the largest `u32` when UPower leaves the end to the
/// firmware.
pub fn limit_end_of(raw: u32) -> Option<u32> {
    (raw > 0 && raw <= 100).then_some(raw)
}

/// The charge: `57 %`.
pub fn charge_text(battery: &Battery) -> String {
    format!(
        "{} %",
        super::displays::model::trim_number(battery.percentage, 0)
    )
}

/// The state in words.
pub fn state_text(state: ChargeState) -> &'static str {
    match state {
        ChargeState::Unknown => "Unknown",
        ChargeState::Charging => "Charging",
        ChargeState::Discharging => "Discharging",
        ChargeState::Empty => "Empty",
        ChargeState::Full => "Fully charged",
        ChargeState::PendingCharge | ChargeState::PendingDischarge => "Not charging",
    }
}

/// A duration in seconds as `1 hour 12 minutes`, `45 minutes`, `less than a minute`.
pub fn duration_text(seconds: u64) -> String {
    let minutes = seconds / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let unit = |count: u64, name: &str| {
        if count == 1 {
            format!("{count} {name}")
        } else {
            format!("{count} {name}s")
        }
    };
    match (hours, minutes) {
        (0, 0) => "less than a minute".to_owned(),
        (0, minutes) => unit(minutes, "minute"),
        (hours, 0) => unit(hours, "hour"),
        (hours, minutes) => format!("{} {}", unit(hours, "hour"), unit(minutes, "minute")),
    }
}

/// The time left: until empty while discharging, until full while charging, else a dash.
pub fn time_text(battery: &Battery) -> String {
    match battery.state {
        ChargeState::Discharging if battery.to_empty > 0 => {
            format!("{} until empty", duration_text(battery.to_empty))
        }
        ChargeState::Charging if battery.to_full > 0 => {
            format!("{} until full", duration_text(battery.to_full))
        }
        _ => "—".to_owned(),
    }
}

/// The power profiles in the order of the button group: the daemon's words and labels.
pub const PROFILES: [(&str, &str); 3] = [
    ("power-saver", "Power saver"),
    ("balanced", "Balanced"),
    ("performance", "Performance"),
];

/// `HandlePowerKey` of elogind's files, the last one wins; `files` are the texts in reading order (the main file,
/// then the drop-ins by name).
pub fn power_key_of(files: &[String]) -> Option<String> {
    let mut found = None;
    for text in files {
        let mut section = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.starts_with(';') || line.is_empty() {
                continue;
            }
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                section = name.to_owned();
            } else if section == "Login"
                && let Some((key, value)) = line.split_once('=')
                && key.trim() == "HandlePowerKey"
            {
                found = Some(value.trim().to_owned());
            }
        }
    }
    found
}

/// What a `HandlePowerKey` value does, in words (elogind's default is power off).
pub fn power_key_text(value: Option<&str>) -> String {
    match value.unwrap_or("poweroff") {
        "poweroff" => "Power off",
        "reboot" => "Restart",
        "halt" => "Halt",
        "kexec" => "Restart with kexec",
        "suspend" => "Suspend",
        "hibernate" => "Hibernate",
        "hybrid-sleep" => "Hybrid sleep",
        "suspend-then-hibernate" => "Suspend, then hibernate",
        "lock" => "Lock the screen",
        "ignore" => "Nothing",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// What elogind does on the power key, from the files under the services' root.
pub fn power_key_action(services: &Services) -> String {
    let mut texts = Vec::new();
    if let Ok(text) = std::fs::read_to_string(services.path(LOGIND_CONF)) {
        texts.push(text);
    }
    if let Ok(entries) = std::fs::read_dir(services.path(LOGIND_CONF_D)) {
        let mut names: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "conf")
            })
            .collect();
        names.sort();
        for path in names {
            if let Ok(text) = std::fs::read_to_string(path) {
                texts.push(text);
            }
        }
    }
    power_key_text(power_key_of(&texts).as_deref())
}

/// The power state the rows follow: UPower's battery and power-profiles-daemon's profile.
pub struct PowerAdapter {
    /// The battery; `None` without one.
    pub battery: Prop<Option<Battery>>,
    /// The active profile's word; `None` before the daemon answers or without it.
    pub profile: Prop<Option<String>>,
    /// The profiles the daemon offers.
    pub offered: Prop<Vec<String>>,
    /// `PerformanceDegraded` (`""`: not degraded).
    pub degraded: Prop<String>,
    /// Whether power-profiles-daemon answers.
    pub profiles_available: Prop<bool>,
    /// The active profile as a value (`balanced` until the daemon answers).
    pub mode: Prop<Variant>,
    /// Whether the mode may be written (the daemon answers).
    pub mode_writable: Prop<bool>,
    /// The health of the battery that powers the system; `None` without one or before UPower answers.
    pub health: Prop<Option<Health>>,
    /// Whether the charge is limited, as a value (`false` until UPower answers).
    pub limit: Prop<Variant>,
    /// Whether the charge limit may be written (the battery supports it).
    pub limit_writable: Prop<bool>,
    services: Rc<Services>,
    profiles: RefCell<Option<PowerProfiles>>,
    held: RefCell<Vec<Subscription>>,
    upower: RefCell<Option<UPower>>,
    bus: RefCell<Option<hypertk_svc_system::Bus>>,
    /// The properties of the battery that powers the system, followed.
    device: RefCell<Option<PropertyCache>>,
    device_subscription: RefCell<Option<Subscription>>,
    /// This adapter, for the callbacks it hands out.
    me: RefCell<Weak<PowerAdapter>>,
}

thread_local! {
    static SHARED: RefCell<Weak<PowerAdapter>> = const { RefCell::new(Weak::new()) };
}

impl PowerAdapter {
    /// The adapter of the services, made when the first row asks for it and shared by the rest while any row holds it.
    pub fn shared(services: &Rc<Services>) -> Rc<PowerAdapter> {
        if let Some(adapter) = SHARED.with(|cell| cell.borrow().upgrade())
            && Rc::ptr_eq(&adapter.services, services)
        {
            return adapter;
        }
        let adapter = Rc::new(PowerAdapter {
            battery: Prop::new(None),
            profile: Prop::new(None),
            offered: Prop::new(Vec::new()),
            degraded: Prop::new(String::new()),
            profiles_available: Prop::new(false),
            mode: Prop::new(Variant::String("balanced".to_owned())),
            mode_writable: Prop::new(false),
            health: Prop::new(None),
            limit: Prop::new(Variant::Boolean(false)),
            limit_writable: Prop::new(false),
            services: services.clone(),
            profiles: RefCell::new(None),
            held: RefCell::new(Vec::new()),
            upower: RefCell::new(None),
            bus: RefCell::new(None),
            device: RefCell::new(None),
            device_subscription: RefCell::new(None),
            me: RefCell::new(Weak::new()),
        });
        *adapter.me.borrow_mut() = Rc::downgrade(&adapter);
        SHARED.with(|cell| *cell.borrow_mut() = Rc::downgrade(&adapter));
        let weak = Rc::downgrade(&adapter);
        let hub = services.clone();
        services.spawn(async move {
            let bus = match hub.system_bus().await {
                Ok(bus) => bus,
                Err(error) => {
                    log::debug!("settings: power: no system bus: {error}");
                    return;
                }
            };
            let Some(adapter) = weak.upgrade() else {
                return;
            };
            adapter.connect(&bus, &weak);
        });
        adapter
    }

    /// Follows UPower and power-profiles-daemon on the bus.
    fn connect(&self, bus: &hypertk_svc_system::Bus, weak: &Weak<PowerAdapter>) {
        *self.bus.borrow_mut() = Some(bus.clone());
        match UPower::new(bus) {
            Ok(upower) => {
                let subscription = upower.subscribe({
                    let weak = weak.clone();
                    move |_: &UPowerChange| {
                        if let Some(adapter) = weak.upgrade() {
                            adapter.read_battery();
                        }
                    }
                });
                self.held.borrow_mut().push(subscription);
                *self.upower.borrow_mut() = Some(upower);
                self.read_battery();
            }
            Err(error) => log::debug!("settings: power: UPower: {error}"),
        }
        match PowerProfiles::new(bus) {
            Ok(profiles) => {
                let subscription = profiles.subscribe({
                    let weak = weak.clone();
                    move |_: &PowerProfilesChange| {
                        if let Some(adapter) = weak.upgrade() {
                            adapter.read_profiles();
                        }
                    }
                });
                self.held.borrow_mut().push(subscription);
                *self.profiles.borrow_mut() = Some(profiles);
                self.read_profiles();
            }
            Err(error) => log::debug!("settings: power: power profiles: {error}"),
        }
    }

    /// Reads the display device.
    fn read_battery(&self) {
        let battery = self
            .upower
            .borrow()
            .as_ref()
            .and_then(UPower::display_device)
            .filter(|device| device.is_present() && device.kind() == DeviceKind::Battery)
            .map(|device| Battery {
                percentage: device.percentage(),
                state: device.state().into(),
                to_empty: device.time_to_empty().as_secs(),
                to_full: device.time_to_full().as_secs(),
            });
        self.battery.set(battery);
        self.follow_device();
    }

    /// The path of the battery that powers the system: the first device of `EnumerateDevices` of that kind.
    fn battery_path(&self) -> Option<String> {
        self.upower
            .borrow()
            .as_ref()?
            .devices()
            .iter()
            .find(|device| device.is_laptop_battery() && device.is_present())
            .map(PowerDevice::path)
    }

    /// Follows the properties of the battery that powers the system (its health and charge limit); another device,
    /// or none, drops the old one.
    fn follow_device(&self) {
        let path = self.battery_path();
        let current = self
            .device
            .borrow()
            .as_ref()
            .map(|cache| cache.path().to_owned());
        if path == current {
            return;
        }
        *self.device_subscription.borrow_mut() = None;
        *self.device.borrow_mut() = None;
        let (Some(path), Some(bus)) = (path, self.bus.borrow().clone()) else {
            self.read_health();
            return;
        };
        match PropertyCache::new(&bus, "org.freedesktop.UPower", &path, UPOWER_DEVICE) {
            Ok(cache) => {
                let weak = self.me.borrow().clone();
                let subscription = cache.subscribe(move |_| {
                    if let Some(adapter) = weak.upgrade() {
                        adapter.read_health();
                    }
                });
                *self.device_subscription.borrow_mut() = Some(subscription);
                *self.device.borrow_mut() = Some(cache);
            }
            Err(error) => log::debug!("settings: power: {path}: {error}"),
        }
        self.read_health();
    }

    /// Reads the health and the charge limit from the followed battery.
    fn read_health(&self) {
        let health = self
            .device
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_loaded())
            .map(|cache| Health {
                capacity: cache.get_as::<f64>("Capacity").unwrap_or(0.0),
                limit_supported: cache
                    .get_as::<bool>("ChargeThresholdSupported")
                    .unwrap_or(false),
                limit_enabled: cache
                    .get_as::<bool>("ChargeThresholdEnabled")
                    .unwrap_or(false),
                limit_end: cache
                    .get_as::<u32>("ChargeEndThreshold")
                    .and_then(limit_end_of),
            });
        self.limit.set(Variant::Boolean(
            health.is_some_and(|health| health.limit_enabled),
        ));
        self.limit_writable
            .set(health.is_some_and(|health| health.limit_supported));
        self.health.set(health);
    }

    /// Asks UPower to limit the charge of the battery, or to charge it fully again (the system may ask the user's
    /// approval first); `Err` with a sentence when it cannot be asked. A refusal of UPower (the call runs on after
    /// this returns) goes to `report` as a sentence.
    pub fn set_charge_limit(
        self: &Rc<Self>,
        on: bool,
        report: Rc<dyn Fn(String)>,
    ) -> Result<(), StoreError> {
        let (Some(bus), Some(path)) = (self.bus.borrow().clone(), self.battery_path()) else {
            return Err(StoreError::Invalid(NO_BATTERY.to_owned()));
        };
        if !self.limit_writable.get_untracked() {
            return Err(StoreError::Invalid(NO_CHARGE_LIMIT.to_owned()));
        }
        let adapter = self.clone();
        self.services.spawn(async move {
            let result = bus
                .call(
                    "org.freedesktop.UPower",
                    &path,
                    UPOWER_DEVICE,
                    "EnableChargeThreshold",
                    &(on,),
                )
                .await;
            match result {
                // UPower announces the new state with a property change; a read now covers a service that does not.
                Ok(_) => adapter.read_health(),
                Err(error) => {
                    log::warn!("settings: power: EnableChargeThreshold: {error}");
                    adapter.read_health();
                    report(format!("The charge limit was not changed: {error}"));
                }
            }
        });
        Ok(())
    }

    /// Reads the profiles.
    fn read_profiles(&self) {
        let guard = self.profiles.borrow();
        let Some(profiles) = guard.as_ref() else {
            return;
        };
        self.profiles_available.set(profiles.is_available());
        self.mode_writable.set(profiles.is_available());
        let active = profiles.active().map(|profile| profile.as_str().to_owned());
        if let Some(word) = &active {
            self.mode.set(Variant::String(word.clone()));
        }
        self.profile.set(active);
        self.offered.set(
            profiles
                .profiles()
                .iter()
                .map(|info| info.profile.as_str().to_owned())
                .collect(),
        );
        self.degraded.set(profiles.performance_degraded());
    }

    /// Asks the daemon for a profile; `Err` with a sentence when it cannot be asked. An answer of the daemon that
    /// refuses (the call runs on after this returns) goes to `report` as a sentence.
    pub fn set_profile(
        self: &Rc<Self>,
        word: &str,
        report: Rc<dyn Fn(String)>,
    ) -> Result<(), StoreError> {
        if !self.profiles_available.get_untracked() {
            return Err(StoreError::Invalid(
                "power-profiles-daemon is not running".to_owned(),
            ));
        }
        if !self
            .offered
            .get_untracked()
            .iter()
            .any(|offered| offered == word)
        {
            return Err(StoreError::Invalid(format!(
                "this device has no {} mode",
                PROFILES
                    .iter()
                    .find(|(known, _)| *known == word)
                    .map_or(word, |(_, label)| label)
                    .to_lowercase()
            )));
        }
        let adapter = self.clone();
        let profile = Profile::parse(word);
        self.services.spawn(async move {
            let service = adapter.profiles.borrow().clone();
            if let Some(service) = service
                && let Err(error) = service.set_active(&profile).await
            {
                log::warn!("settings: power: {error}");
                report(format!("The power mode was not changed: {error}"));
            }
        });
        Ok(())
    }
}

/// The page.
pub fn page() -> PageSpec {
    let idle = Condition::True(KeyRef::new(keys::IDLE_ENABLED));
    PageSpec::new(PAGE_ID, PAGE_ID, "Power and lock", "power_settings_new")
        .hint("Battery, power mode, sleep, dimming, lock")
        .keywords(&[
            "power",
            "battery",
            "suspend",
            "sleep",
            "blank screen",
            "power saver",
            "performance",
            "power button",
            "hibernate",
            "idle",
            "lock",
            "screen lock",
            "automatic lock",
            "dim",
            "fade",
            "timeout",
            "inactive",
            "dpms",
        ])
        .section(SectionSpec::new(
            "Battery",
            vec![
                RowSpec::info("power/battery/charge", "Charge", charge_info).icon("battery_full"),
                RowSpec::info("power/battery/state", "State", state_info).icon("bolt"),
                RowSpec::info("power/battery/time", "Time left", time_info).icon("schedule"),
                RowSpec::info("power/battery/health", "Battery health", health_info)
                    .summary("What the full battery holds now, compared with when it was new.")
                    .icon("health_and_safety"),
                RowSpec::source("power/battery/limit", "Preserve battery health", charge_limit_source)
                    .summary("Stops charging before the battery is full, which wears it less. The limit is the one UPower or the battery's firmware sets; the system may ask for approval.")
                    .icon("battery_charging_80")
                    .control(ControlKind::TOGGLE)
                    .available(limit_availability),
                RowSpec::key(keys::SHOW_BATTERY_PERCENTAGE, "Show battery percentage")
                    .summary("Writes the charge as a number beside the battery icon in the panel.")
                    .icon("percent")
                    .read_only(NO_BATTERY_NUMBER),
            ],
        )
        .shown_if(battery_present))
        .section(SectionSpec::new(
            "Power mode",
            vec![
                RowSpec::source("power/mode", "Power mode", power_mode_source)
                    .summary("Trades speed for battery life.")
                    .icon("speed")
                    .control(ControlKind::button_group(&PROFILES)),
                RowSpec::info("power/performance", "Performance mode", performance_info)
                    .summary("Whether the performance mode is limited right now.")
                    .icon("rocket_launch"),
            ],
        ))
        .section(SectionSpec::new(
            "Idle policy",
            vec![
                RowSpec::key(keys::IDLE_ENABLED, "Idle policy")
                    .summary("Dims the screen, locks the session, turns the screens off and suspends after their times. Off, none of these comes; the screen saver has its own switch.")
                    .icon("bedtime")
                    .keywords(&["idle timeouts"]),
                RowSpec::key(keys::HONOR_INHIBITORS, "Honour apps that keep the screen on")
                    .summary("Programs that ask to keep the screen on, such as video players, hold the idle stages back.")
                    .icon("do_not_disturb_on")
                    .enabled_when(idle.clone()),
            ],
        ))
        .section(SectionSpec::new(
            "Screen",
            vec![
                crate::pages::desktop::keep_awake::row(),
                durations::row(
                    "power/blank-ac",
                    "Blank screen on AC power",
                    keys::DISPLAYS_OFF_AC,
                    "Turns the screens off after this long without input.",
                )
                .enabled_when(idle.clone()),
                durations::row(
                    "power/blank-battery",
                    "Blank screen on battery",
                    keys::DISPLAYS_OFF_BATTERY,
                    "Turns the screens off after this long without input.",
                )
                .enabled_when(idle.clone()),
            ],
        ))
        .section(SectionSpec::new(
            "Dimming",
            vec![
                dim::row(keys::DIM_AC, "Dim on AC power")
                    .summary("Time without input before the screen dims; Never keeps it from dimming.")
                    .keywords(&["fade", "dim"])
                    .enabled_when(idle.clone()),
                dim::row(keys::DIM_BATTERY, "Dim on battery")
                    .summary("Time without input before the screen dims; Never keeps it from dimming.")
                    .keywords(&["fade", "dim"])
                    .enabled_when(idle.clone()),
                RowSpec::key(keys::DIM_LEVEL, "Dim level")
                    .summary("How dark the screen gets while it is dimmed.")
                    .control(ControlKind::slider(0.1, 0.9, 0.05, Unit::Fraction))
                    .enabled_when(idle.clone()),
                RowSpec::key(keys::FADE_SECONDS, "Fade")
                    .summary("How long the screen fades to black before it locks and before the screens turn off; 0 skips the fade.")
                    .control(ControlKind::slider(0.0, 60.0, 1.0, Unit::Seconds))
                    .enabled_when(idle.clone()),
            ],
        ))
        .section(
            SectionSpec::new(
                "Automatic suspend",
                vec![
                    durations::row(
                        "power/suspend-ac",
                        "Suspend on AC power",
                        keys::SUSPEND_AC,
                        "Puts the computer to sleep after this long without input.",
                    )
                    .enabled_when(idle.clone()),
                    durations::row(
                        "power/suspend-battery",
                        "Suspend on battery",
                        keys::SUSPEND_BATTERY,
                        "Puts the computer to sleep after this long without input.",
                    )
                    .enabled_when(idle.clone()),
                    RowSpec::key(keys::SUSPEND_ACTION_AC, "How to sleep on AC power")
                        .labels(&SLEEP_LABELS)
                        .enabled_when(idle.clone()),
                    RowSpec::key(keys::SUSPEND_ACTION_BATTERY, "How to sleep on battery")
                        .labels(&SLEEP_LABELS)
                        .enabled_when(idle.clone()),
                ],
            )
            .footer("These delays work while the idle policy is on."),
        )
        .section(SectionSpec::new(
            "Lock",
            vec![
                RowSpec::custom(
                    keys::LOCK_AC,
                    "Lock after (on AC power)",
                    &[keys::LOCK_AC],
                    build_lock_delay,
                )
                .summary("The idle time after which the session locks.")
                .icon("lock_clock")
                .keywords(&["lock", "screen lock", "automatic lock"])
                .enabled_when(idle.clone()),
                RowSpec::custom(
                    keys::LOCK_BATTERY,
                    "Lock after (on battery)",
                    &[keys::LOCK_BATTERY],
                    build_lock_delay,
                )
                .icon("battery_android_full")
                .keywords(&["lock", "screen lock", "automatic lock"])
                .enabled_when(idle.clone()),
                RowSpec::key(keys::LOCK_BEFORE_SUSPEND, "Lock before suspend")
                    .summary("Lock the session before the system goes to sleep.")
                    .icon("lock"),
                dim::locked_row(keys::LOCKED_DISPLAYS_OFF, "Turn screens off while locked")
                    .summary("Switches the displays off after this much time without input while the lock screen is up; Never keeps them on.")
                    .icon("monitor")
                    .keywords(&["screen", "blank", "dpms", "display"]),
                RowSpec::link(
                    "power/lock-notifications",
                    "Notifications on the lock screen",
                    "notifications",
                )
                .icon("notifications"),
            ],
        ))
        .section(SectionSpec::new(
            "Buttons",
            vec![
                RowSpec::compositor(&super::options::DESKTOP_POWER_BUTTON, "Power button")
                    .summary("Suspend the device and wake its displays with the power button, or leave the button to the system.")
                    .labels(&POWER_BUTTON_LABELS),
                RowSpec::info("power/power-button", "The system's power button action", power_button_info)
                    .summary("What elogind does with the button when HyperWM leaves it to elogind: with As the system says, and with Automatic on a desktop computer.")
                    .read_only(POWER_BUTTON_REASON),
            ],
        ))
}

/// The delays offered for locking, in seconds (docs/SETTINGS.md section 5.8).
pub const LOCK_DELAYS: [u32; 8] = [0, 30, 60, 120, 180, 300, 1800, 3600];

/// The control of the Lock after rows: the delays of [`LOCK_DELAYS`] and Custom.
fn build_lock_delay(context: &Rc<PageContext>, row: &RowSpec) -> Rc<dyn Control> {
    crate::pages::system::delay::build(context, row, &LOCK_DELAYS)
}

/// The rows of the shell's dimming and lock delays, over the controls of the Desktop module's idle times.
mod dim {
    use crate::page::RowSpec;
    use crate::pages::desktop::duration;

    /// A row of a dimming delay.
    pub(super) fn row(key: &'static str, title: &'static str) -> RowSpec {
        duration::row(key, title, duration::build_dim)
    }

    /// A row of the delay after which a locked session's displays turn off.
    pub(super) fn locked_row(key: &'static str, title: &'static str) -> RowSpec {
        duration::row(key, title, duration::build_locked)
    }
}

/// The labels of logind's sleep methods.
const SLEEP_LABELS: [(&str, &str); 4] = [
    ("suspend", "Suspend"),
    ("hibernate", "Hibernate"),
    ("suspend-then-hibernate", "Suspend, then hibernate"),
    ("hybrid-sleep", "Hybrid sleep"),
];

/// A text memo over the battery, `none` while there is no battery.
fn battery_text(
    context: &Rc<PageContext>,
    none: &'static str,
    text: fn(&Battery) -> String,
) -> Memo<String> {
    let adapter = PowerAdapter::shared(&context.services);
    let battery = adapter.battery.clone();
    Memo::new(move || {
        // The adapter lives as long as the memo that reads it.
        let _keep = &adapter;
        battery.get().as_ref().map_or_else(|| none.to_owned(), text)
    })
}

/// Whether UPower reports a battery: the Battery section is hidden without one (docs/SETTINGS.md section 5.8).
fn battery_present(context: &Rc<PageContext>) -> Memo<bool> {
    let adapter = PowerAdapter::shared(&context.services);
    let battery = adapter.battery.clone();
    Memo::new(move || {
        let _keep = &adapter;
        battery.get().is_some()
    })
}

fn charge_info(context: &Rc<PageContext>) -> Memo<String> {
    battery_text(context, "No battery", charge_text)
}

fn state_info(context: &Rc<PageContext>) -> Memo<String> {
    battery_text(context, "No battery", |battery| {
        state_text(battery.state).to_owned()
    })
}

fn time_info(context: &Rc<PageContext>) -> Memo<String> {
    battery_text(context, "—", time_text)
}

/// The health of the battery as text, `No battery` without one and a dash while UPower has not answered.
fn health_info(context: &Rc<PageContext>) -> Memo<String> {
    let adapter = PowerAdapter::shared(&context.services);
    let (battery, health) = (adapter.battery.clone(), adapter.health.clone());
    Memo::new(move || {
        let _keep = &adapter;
        match (battery.get(), health.get()) {
            (None, _) => "No battery".to_owned(),
            (Some(_), Some(health)) => health_text(&health),
            (Some(_), None) => "—".to_owned(),
        }
    })
}

/// Whether the charge limit can be switched, and why not.
fn limit_availability(context: &Rc<PageContext>) -> Memo<Availability> {
    let adapter = PowerAdapter::shared(&context.services);
    let (battery, health) = (adapter.battery.clone(), adapter.health.clone());
    Memo::new(move || {
        let _keep = &adapter;
        match (battery.get(), health.get()) {
            (None, _) => Availability::Unavailable(NO_BATTERY.to_owned()),
            (Some(_), Some(health)) if health.limit_supported => Availability::Available,
            _ => Availability::Unavailable(NO_CHARGE_LIMIT.to_owned()),
        }
    })
}

/// The key information of the charge limit value.
fn limit_info() -> KeyInfo {
    KeyInfo {
        key: KeyRef::new("/org/freedesktop/UPower/Device/ChargeThresholdEnabled"),
        schema_id: UPOWER_DEVICE.to_owned(),
        name: "ChargeThresholdEnabled".to_owned(),
        value_type: Variant::Boolean(false).variant_type(),
        default: Variant::Boolean(false),
        summary: "Whether the charge of the battery is limited".to_owned(),
        description: String::new(),
        range: None,
        choices: Vec::new(),
        kind: KeyKind::Bool,
        order: 0,
    }
}

/// The charge limit as a value: whether UPower limits the charge, switched through UPower.
fn charge_limit_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let adapter = PowerAdapter::shared(&context.services);
    let (value, writable) = (adapter.limit.clone(), adapter.limit_writable.clone());
    let write: WriteFn = {
        let (adapter, overlay) = (adapter.clone(), context.overlay.clone());
        Rc::new(move |next: &Variant| match next.as_bool() {
            Some(on) => {
                let overlay = overlay.clone();
                adapter.set_charge_limit(on, Rc::new(move |text: String| overlay.snackbar(&text)))
            }
            None => Err(StoreError::Invalid("expected on or off".to_owned())),
        })
    };
    Some(BoundValue::new(PropSource::new(
        limit_info(),
        value,
        writable,
        write,
    )))
}

/// Whether the performance mode is limited.
fn performance_info(context: &Rc<PageContext>) -> Memo<String> {
    let adapter = PowerAdapter::shared(&context.services);
    let (available, offered, degraded) = (
        adapter.profiles_available.clone(),
        adapter.offered.clone(),
        adapter.degraded.clone(),
    );
    Memo::new(move || {
        let _keep = &adapter;
        if !available.get() {
            "power-profiles-daemon is not running".to_owned()
        } else if !offered.get().iter().any(|word| word == "performance") {
            "Not offered by this device".to_owned()
        } else {
            match degraded.get().as_str() {
                "" => "Available".to_owned(),
                "lap-detected" => "Limited: the computer is on a lap".to_owned(),
                "high-operating-temperature" => "Limited: the computer is hot".to_owned(),
                other => format!("Limited: {other}"),
            }
        }
    })
}

/// The power button's action.
fn power_button_info(context: &Rc<PageContext>) -> Memo<String> {
    ui::constant(power_key_action(&context.services))
}

/// The key information of the power mode value.
fn mode_info() -> KeyInfo {
    let nicks: Vec<String> = PROFILES
        .iter()
        .map(|(word, _)| (*word).to_owned())
        .collect();
    KeyInfo {
        key: KeyRef::new("/org/freedesktop/UPower/PowerProfiles/ActiveProfile"),
        schema_id: "org.freedesktop.UPower.PowerProfiles".to_owned(),
        name: "ActiveProfile".to_owned(),
        value_type: Variant::String(String::new()).variant_type(),
        default: Variant::String("balanced".to_owned()),
        summary: "The power mode".to_owned(),
        description: String::new(),
        range: None,
        choices: nicks.clone(),
        kind: KeyKind::Enum { nicks },
        order: 0,
    }
}

/// The power mode as a value: the active profile, written through the daemon.
fn power_mode_source(context: &Rc<PageContext>) -> Option<BoundValue> {
    let adapter = PowerAdapter::shared(&context.services);
    let (value, writable) = (adapter.mode.clone(), adapter.mode_writable.clone());
    let write: WriteFn = {
        let (adapter, overlay) = (adapter.clone(), context.overlay.clone());
        Rc::new(move |next: &Variant| match next.as_str() {
            Some(word) => {
                let overlay = overlay.clone();
                adapter.set_profile(word, Rc::new(move |text: String| overlay.snackbar(&text)))
            }
            None => Err(StoreError::Invalid("expected a profile".to_owned())),
        })
    };
    Some(BoundValue::new(PropSource::new(
        mode_info(),
        value,
        writable,
        write,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(state: ChargeState, to_empty: u64, to_full: u64) -> Battery {
        Battery {
            percentage: 57.0,
            state,
            to_empty,
            to_full,
        }
    }

    #[test]
    fn the_battery_reads_as_percent_state_and_time() {
        let discharging = battery(ChargeState::Discharging, 4320, 0);
        assert_eq!(charge_text(&discharging), "57 %");
        assert_eq!(state_text(discharging.state), "Discharging");
        assert_eq!(time_text(&discharging), "1 hour 12 minutes until empty");
        let charging = battery(ChargeState::Charging, 0, 2700);
        assert_eq!(time_text(&charging), "45 minutes until full");
        // Unknown times and full batteries show a dash.
        assert_eq!(time_text(&battery(ChargeState::Discharging, 0, 0)), "—");
        assert_eq!(time_text(&battery(ChargeState::Full, 0, 0)), "—");
        assert_eq!(state_text(ChargeState::Full), "Fully charged");
        assert_eq!(state_text(ChargeState::PendingCharge), "Not charging");
    }

    #[test]
    fn durations_have_singular_and_plural_units() {
        assert_eq!(duration_text(30), "less than a minute");
        assert_eq!(duration_text(60), "1 minute");
        assert_eq!(duration_text(3600), "1 hour");
        assert_eq!(duration_text(3660), "1 hour 1 minute");
        assert_eq!(duration_text(7320), "2 hours 2 minutes");
    }

    #[test]
    fn upower_states_map_one_to_one() {
        assert_eq!(
            ChargeState::from(DeviceState::Charging),
            ChargeState::Charging
        );
        assert_eq!(
            ChargeState::from(DeviceState::FullyCharged),
            ChargeState::Full
        );
        assert_eq!(
            ChargeState::from(DeviceState::PendingDischarge),
            ChargeState::PendingDischarge
        );
        assert_eq!(
            ChargeState::from(DeviceState::Unknown),
            ChargeState::Unknown
        );
    }

    #[test]
    fn the_last_handle_power_key_wins() {
        let main = "[Login]\n#HandlePowerKey=poweroff\nHandlePowerKey=suspend\n".to_owned();
        let drop_in = "[Login]\nHandlePowerKey=hibernate\n".to_owned();
        assert_eq!(
            power_key_of(std::slice::from_ref(&main)).as_deref(),
            Some("suspend")
        );
        assert_eq!(power_key_of(&[main, drop_in]).as_deref(), Some("hibernate"));
        assert_eq!(
            power_key_of(&["[Login]\n#HandlePowerKey=ignore\n".to_owned()]),
            None
        );
        // Another section's key of the same name does not count.
        assert_eq!(
            power_key_of(&["[Other]\nHandlePowerKey=reboot\n".to_owned()]),
            None
        );
        assert_eq!(power_key_of(&[]), None);
    }

    #[test]
    fn the_power_key_has_words_and_a_default() {
        assert_eq!(power_key_text(None), "Power off");
        assert_eq!(
            power_key_text(Some("suspend-then-hibernate")),
            "Suspend, then hibernate"
        );
        assert_eq!(power_key_text(Some("ignore")), "Nothing");
        assert_eq!(power_key_text(Some("something")), "something");
    }

    #[test]
    fn the_power_button_is_read_from_files_under_the_root() {
        let dir = crate::testing::tmp_dir("settings-devices-logind");
        let services = Services::new(crate::services::ServiceConfig::headless(&dir), None);
        assert_eq!(power_key_action(&services), "Power off");
        let conf = services.path(LOGIND_CONF);
        std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
        std::fs::write(&conf, "[Login]\nHandlePowerKey=suspend\n").unwrap();
        assert_eq!(power_key_action(&services), "Suspend");
        let drop_ins = services.path(LOGIND_CONF_D);
        std::fs::create_dir_all(&drop_ins).unwrap();
        std::fs::write(drop_ins.join("10-a.conf"), "[Login]\nHandlePowerKey=lock\n").unwrap();
        std::fs::write(
            drop_ins.join("20-b.conf"),
            "[Login]\nHandlePowerKey=reboot\n",
        )
        .unwrap();
        std::fs::write(
            drop_ins.join("30-skipped.txt"),
            "[Login]\nHandlePowerKey=halt\n",
        )
        .unwrap();
        assert_eq!(power_key_action(&services), "Restart");
    }

    /// The services on a private bus standing in for the system bus; `None` (the test prints "skipped") without
    /// dbus-daemon.
    fn services_on(
        bus: &hypertk_dbus::testing::PrivateBus,
        event_loop: &hypertk::core::EventLoop,
        name: &str,
    ) -> Rc<Services> {
        let dir = crate::testing::tmp_dir(name);
        let mut config = crate::services::ServiceConfig::headless(&dir);
        config.system_bus = crate::services::BusAddress::Address(bus.address().to_owned());
        Services::new(config, Some(event_loop.clone()))
    }

    #[test]
    fn the_battery_follows_upower() {
        use crate::pages::devices::testkit::fakes::{FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdbat") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let fake = FakeUPower::start(&bus, true, 57.0);
        let services = services_on(&bus, &event_loop, "settings-devices-battery");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.battery.get_untracked().is_some()),
        );
        let battery = adapter.battery.get_untracked().expect("a battery");
        assert_eq!(charge_text(&battery), "57 %");
        assert_eq!(battery.state, ChargeState::Discharging);
        assert_eq!(time_text(&battery), "1 hour 12 minutes until empty");
        // The next row finds the same adapter.
        assert!(Rc::ptr_eq(&adapter, &PowerAdapter::shared(&services)));
        let _ = &fake;
    }

    #[test]
    fn without_a_battery_there_is_none() {
        use crate::pages::devices::testkit::fakes::{FakeProfiles, FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdnobat") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let _upower = FakeUPower::start(&bus, false, 0.0);
        let _profiles = FakeProfiles::start(&bus, &["balanced"], "balanced", "");
        let services = services_on(&bus, &event_loop, "settings-devices-nobattery");
        let adapter = PowerAdapter::shared(&services);
        // Wait for the daemon that answers last, then look at the battery.
        run(
            &event_loop,
            until(|| adapter.profiles_available.get_untracked()),
        );
        assert_eq!(adapter.battery.get_untracked(), None);
    }

    #[test]
    fn the_health_and_the_charge_limit_are_read_from_and_written_through_upower() {
        use crate::pages::devices::testkit::fakes::{FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdhealth") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let fake = FakeUPower::start(&bus, true, 57.0);
        let services = services_on(&bus, &event_loop, "settings-devices-health");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.health.get_untracked().is_some()),
        );
        let health = adapter.health.get_untracked().expect("a battery");
        assert_eq!(health.capacity, 91.0);
        assert!(health.limit_supported && !health.limit_enabled);
        assert_eq!(health.limit_end, Some(80));
        assert_eq!(health_text(&health), "91 % of its original capacity");
        assert!(adapter.limit_writable.get_untracked());
        assert_eq!(adapter.limit.get_untracked(), Variant::Boolean(false));
        // Switching the limit on asks UPower, and its announcement of the property is what the page then shows.
        adapter
            .set_charge_limit(true, Rc::new(|_: String| {}))
            .expect("the request is sent");
        run(
            &event_loop,
            until(|| {
                fake.log
                    .all()
                    .iter()
                    .any(|call| call == "EnableChargeThreshold(true)")
            }),
        );
        run(
            &event_loop,
            until(|| adapter.limit.get_untracked() == Variant::Boolean(true)),
        );
        let health = adapter.health.get_untracked().expect("a battery");
        assert_eq!(
            health_text(&health),
            "91 % of its original capacity, charging stops at 80 %"
        );
        adapter
            .set_charge_limit(false, Rc::new(|_: String| {}))
            .expect("the request is sent");
        run(
            &event_loop,
            until(|| adapter.limit.get_untracked() == Variant::Boolean(false)),
        );
        assert_eq!(
            fake.log.all(),
            [
                "EnableChargeThreshold(true)",
                "EnableChargeThreshold(false)"
            ]
        );
    }

    #[test]
    fn a_refused_charge_limit_is_told_and_a_battery_that_cannot_be_limited_says_so() {
        use crate::pages::devices::testkit::fakes::{FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdlimit") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let fake = FakeUPower::start(&bus, true, 57.0);
        fake.device.lock().unwrap().refuse_limit = true;
        let services = services_on(&bus, &event_loop, "settings-devices-limit-refused");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.health.get_untracked().is_some()),
        );
        let told: Rc<RefCell<Vec<String>>> = Rc::default();
        let sink = told.clone();
        adapter
            .set_charge_limit(
                true,
                Rc::new(move |text: String| sink.borrow_mut().push(text)),
            )
            .expect("the request is sent");
        run(&event_loop, until(|| !told.borrow().is_empty()));
        assert!(
            told.borrow()[0].starts_with("The charge limit was not changed: "),
            "{:?}",
            told.borrow()
        );
        assert_eq!(adapter.limit.get_untracked(), Variant::Boolean(false));
        assert!(fake.log.all().is_empty());

        // A battery whose firmware has no thresholds: no request is sent.
        let other = hypertk_dbus::testing::PrivateBus::start("sdlimit2").expect("a second bus");
        let fake = FakeUPower::start(&other, true, 57.0);
        fake.device.lock().unwrap().limit_supported = false;
        let services = services_on(&other, &event_loop, "settings-devices-limit-unsupported");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.health.get_untracked().is_some()),
        );
        assert!(!adapter.limit_writable.get_untracked());
        let refused = adapter
            .set_charge_limit(true, Rc::new(|_: String| {}))
            .expect_err("no limit on this battery");
        assert_eq!(refused.to_string(), NO_CHARGE_LIMIT);
        assert!(fake.log.all().is_empty());
    }

    #[test]
    fn the_battery_health_rows_show_upowers_figures_and_the_switch_asks_upower() {
        use crate::frame::page_view::PageView;
        use crate::pages::devices::testkit::fakes::{FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdhrows") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let fake = FakeUPower::start(&bus, true, 57.0);
        let services = services_on(&bus, &event_loop, "settings-devices-health-rows");
        let context = crate::testing::context_on(crate::testing::gnome_store(), services);
        let view = PageView::new(&context, &page());
        let health = view.row("power/battery/health").expect("the health row");
        let limit = view.row("power/battery/limit").expect("the limit row");
        // The Battery section shows once UPower reports the battery (docs/SETTINGS.md section 5.8).
        run(&event_loop, until(|| health.item().effective_visible()));
        run(
            &event_loop,
            until(|| health.report()["text"] == "91 % of its original capacity"),
        );
        // A battery whose charge can be limited has the switch on, and off as it is.
        run(&event_loop, until(|| limit.enabled()));
        assert_eq!(limit.report()["text"], "Off");
        limit.control().expect("a control").activate();
        run(
            &event_loop,
            until(|| {
                fake.log
                    .all()
                    .iter()
                    .any(|call| call == "EnableChargeThreshold(true)")
            }),
        );
        run(&event_loop, until(|| limit.report()["text"] == "On"));
        run(
            &event_loop,
            until(|| {
                health.report()["text"] == "91 % of its original capacity, charging stops at 80 %"
            }),
        );
        // UPower announces a change made by someone else (a command, another program): the switch follows.
        fake.device.lock().unwrap().limit_enabled = false;
        fake.notify_limit_changed();
        run(&event_loop, until(|| limit.report()["text"] == "Off"));
    }

    #[test]
    fn without_a_battery_the_health_rows_say_so_and_the_switch_is_off_with_its_reason() {
        use crate::frame::page_view::PageView;
        use crate::pages::devices::testkit::fakes::{FakeProfiles, FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdnohrow") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let _upower = FakeUPower::start(&bus, false, 0.0);
        let profiles = FakeProfiles::start(&bus, &["balanced"], "balanced", "");
        let services = services_on(&bus, &event_loop, "settings-devices-no-health-rows");
        let adapter = PowerAdapter::shared(&services);
        let context = crate::testing::context_on(crate::testing::gnome_store(), services);
        let view = PageView::new(&context, &page());
        run(
            &event_loop,
            until(|| adapter.profiles_available.get_untracked()),
        );
        let health = view.row("power/battery/health").expect("the health row");
        let limit = view.row("power/battery/limit").expect("the limit row");
        assert_eq!(health.report()["text"], "No battery");
        let report = limit.report();
        assert_eq!(report["read_only"], true, "{report}");
        assert_eq!(report["reason"], NO_BATTERY);
        assert!(!limit.enabled());
        // Without a battery the whole Battery section is hidden (docs/SETTINGS.md section 5.8); the other sections
        // show.
        for id in [
            "power/battery/charge",
            "power/battery/health",
            "power/battery/limit",
            keys::SHOW_BATTERY_PERCENTAGE,
        ] {
            let row = view.row(id).expect("built");
            assert!(!row.item().effective_visible(), "{id} is hidden");
        }
        assert!(view.row("power/mode").unwrap().item().effective_visible());
        let _ = &profiles;
    }

    #[test]
    fn a_battery_that_cannot_be_limited_gives_the_switch_its_reason() {
        use crate::frame::page_view::PageView;
        use crate::pages::devices::testkit::fakes::{FakeUPower, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdunsup") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let fake = FakeUPower::start(&bus, true, 57.0);
        fake.device.lock().unwrap().limit_supported = false;
        let services = services_on(&bus, &event_loop, "settings-devices-unsupported-rows");
        let context = crate::testing::context_on(crate::testing::gnome_store(), services);
        let view = PageView::new(&context, &page());
        let health = view.row("power/battery/health").expect("the health row");
        let limit = view.row("power/battery/limit").expect("the limit row");
        run(
            &event_loop,
            until(|| health.report()["text"] == "91 % of its original capacity"),
        );
        let report = limit.report();
        assert_eq!(report["reason"], NO_CHARGE_LIMIT, "{report}");
        assert!(!limit.enabled());
    }

    #[test]
    fn health_has_words_for_every_figure() {
        let health = |capacity, enabled, end| Health {
            capacity,
            limit_supported: true,
            limit_enabled: enabled,
            limit_end: end,
        };
        assert_eq!(
            health_text(&health(91.4, false, Some(80))),
            "91 % of its original capacity"
        );
        assert_eq!(health_text(&health(0.0, false, None)), "Unknown");
        // The end of the limit shows only while it is on, and only when UPower names it.
        assert_eq!(
            health_text(&health(88.0, true, Some(60))),
            "88 % of its original capacity, charging stops at 60 %"
        );
        assert_eq!(
            health_text(&health(88.0, true, None)),
            "88 % of its original capacity"
        );
        // 0 and the largest unsigned integer both mean "left to the firmware".
        assert_eq!(limit_end_of(0), None);
        assert_eq!(limit_end_of(u32::MAX), None);
        assert_eq!(limit_end_of(80), Some(80));
    }

    #[test]
    fn the_power_mode_is_read_and_written_through_power_profiles_daemon() {
        use crate::pages::devices::testkit::fakes::{FakeProfiles, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdmode") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let profiles = FakeProfiles::start(
            &bus,
            &["power-saver", "balanced"],
            "balanced",
            "lap-detected",
        );
        let services = services_on(&bus, &event_loop, "settings-devices-mode");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.profiles_available.get_untracked()),
        );
        assert_eq!(
            adapter.mode.get_untracked(),
            Variant::String("balanced".to_owned())
        );
        assert_eq!(adapter.offered.get_untracked(), ["power-saver", "balanced"]);
        assert_eq!(adapter.degraded.get_untracked(), "lap-detected");
        // Power saver is offered: the daemon is asked for exactly that.
        adapter
            .set_profile("power-saver", Rc::new(|_: String| {}))
            .expect("an offered profile");
        run(
            &event_loop,
            until(|| {
                profiles
                    .log
                    .all()
                    .iter()
                    .any(|call| call == "ActiveProfile=power-saver")
            }),
        );
        run(
            &event_loop,
            until(|| adapter.mode.get_untracked() == Variant::String("power-saver".to_owned())),
        );
        // Performance is not offered by this daemon: refused with a sentence, nothing is sent.
        let refused = adapter
            .set_profile("performance", Rc::new(|_: String| {}))
            .expect_err("an unoffered profile");
        assert_eq!(refused.to_string(), "this device has no performance mode");
        assert_eq!(profiles.log.all(), ["ActiveProfile=power-saver"]);
    }

    #[test]
    fn a_refusal_of_the_daemon_is_told_to_the_user() {
        use crate::pages::devices::testkit::fakes::{FakeProfiles, run, until};
        let Some(bus) = hypertk_dbus::testing::PrivateBus::start("sdrefuse") else {
            eprintln!("skipped: dbus-daemon is not installed");
            return;
        };
        let event_loop = hypertk::core::EventLoop::new().unwrap();
        let profiles = FakeProfiles::start_refusing(&bus, &["power-saver", "balanced"], "balanced");
        let services = services_on(&bus, &event_loop, "settings-devices-refuse");
        let adapter = PowerAdapter::shared(&services);
        run(
            &event_loop,
            until(|| adapter.profiles_available.get_untracked()),
        );
        let told: Rc<RefCell<Vec<String>>> = Rc::default();
        let sink = told.clone();
        adapter
            .set_profile(
                "power-saver",
                Rc::new(move |text: String| sink.borrow_mut().push(text)),
            )
            .expect("the request is sent");
        run(&event_loop, until(|| !told.borrow().is_empty()));
        assert!(
            told.borrow()[0].starts_with("The power mode was not changed: "),
            "{:?}",
            told.borrow()
        );
        // The mode shown stays the daemon's own.
        assert_eq!(
            adapter.mode.get_untracked(),
            Variant::String("balanced".to_owned())
        );
        assert!(profiles.log.all().is_empty(), "{:?}", profiles.log.all());
    }

    #[test]
    fn the_power_mode_cannot_be_set_without_the_daemon() {
        let dir = crate::testing::tmp_dir("settings-devices-nodaemon");
        let services = Services::new(crate::services::ServiceConfig::headless(&dir), None);
        let adapter = PowerAdapter::shared(&services);
        assert!(!adapter.mode_writable.get_untracked());
        let error = adapter
            .set_profile("balanced", Rc::new(|_: String| {}))
            .expect_err("no daemon");
        assert!(
            error
                .to_string()
                .contains("power-profiles-daemon is not running"),
            "{error}"
        );
        assert_eq!(adapter.battery.get_untracked(), None);
    }

    #[test]
    fn the_page_is_the_contracts_sections_and_keys() {
        let page = page();
        assert_eq!(page.id, "power");
        assert_eq!(page.title, "Power and lock");
        let titles: Vec<Option<&str>> = page.sections.iter().map(|s| s.title).collect();
        assert_eq!(
            titles,
            [
                Some("Battery"),
                Some("Power mode"),
                Some("Idle policy"),
                Some("Screen"),
                Some("Dimming"),
                Some("Automatic suspend"),
                Some("Lock"),
                Some("Buttons")
            ]
        );
        let keys: Vec<String> = page
            .placed_keys()
            .iter()
            .map(|k| k.path().to_owned())
            .collect();
        // The 9 of before, the idle policy's two (the switch and the inhibitors), the 4 of dimming and the 4 of lock.
        assert_eq!(keys.len(), 9 + 2 + 4 + 4, "{keys:?}");
        for expected in [
            keys::IDLE_ENABLED,
            keys::HONOR_INHIBITORS,
            keys::DIM_AC,
            keys::DIM_BATTERY,
            keys::DIM_LEVEL,
            keys::FADE_SECONDS,
            keys::LOCK_AC,
            keys::LOCK_BATTERY,
            keys::LOCK_BEFORE_SUSPEND,
            keys::LOCKED_DISPLAYS_OFF,
            keys::SHOW_BATTERY_PERCENTAGE,
            crate::pages::desktop::keep_awake::KEEP_AWAKE,
            keys::DISPLAYS_OFF_AC,
            keys::DISPLAYS_OFF_BATTERY,
            keys::SUSPEND_AC,
            keys::SUSPEND_BATTERY,
            keys::SUSPEND_ACTION_AC,
            keys::SUSPEND_ACTION_BATTERY,
            super::super::options::DESKTOP_POWER_BUTTON.key,
        ] {
            assert!(keys.iter().any(|key| key == expected), "{expected}");
        }
        let button = page
            .row("power/power-button")
            .expect("the power button row");
        assert_eq!(button.read_only, Some(POWER_BUTTON_REASON));
        // Show battery percentage is GNOME's, and says why this desktop cannot do it.
        let number = page
            .row(keys::SHOW_BATTERY_PERCENTAGE)
            .expect("the battery percentage row");
        assert_eq!(number.read_only, Some(NO_BATTERY_NUMBER));
    }
}
