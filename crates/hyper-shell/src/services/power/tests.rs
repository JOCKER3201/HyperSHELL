// hyper-shell, no QML counterpart: the tests of the Power adapter: headless requests, and against a fake
// power-profiles-daemon and a fake logind manager on a private bus standing in for the system bus. Expected calls from
// power-profiles-daemon's documented interface (`ActiveProfile` read and written through
// `org.freedesktop.DBus.Properties`) and org.freedesktop.login1(5) (`PowerOff(b interactive)`, `Reboot(b)`,
// `Suspend(b)` on the manager), never from the adapter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use hypertk_dbus::zvariant::Value;

use super::*;
use crate::services::fakes::{CallLog, fake_service, private_bus, run, until};

#[test]
fn a_headless_adapter_records_its_requests() {
    let power = Power::headless();
    power.set_profile(PowerProfile::PowerSaver);
    power.run(PowerAction::PowerOff);
    power.run(PowerAction::Reboot);
    power.run(PowerAction::Suspend);
    assert_eq!(
        power.recorded(),
        ["profile power-saver", "poweroff", "reboot", "suspend"]
    );
}

struct FakeProfiles {
    active: Arc<Mutex<String>>,
    log: CallLog,
}

#[zbus::interface(name = "org.freedesktop.UPower.PowerProfiles")]
impl FakeProfiles {
    #[zbus(property)]
    fn active_profile(&self) -> String {
        self.active.lock().unwrap().clone()
    }

    #[zbus(property)]
    fn set_active_profile(&mut self, value: String) {
        self.log.push(format!("ActiveProfile={value}"));
        *self.active.lock().unwrap() = value;
    }

    #[zbus(property)]
    fn profiles(&self) -> Vec<HashMap<String, Value<'static>>> {
        ["power-saver", "balanced", "performance"]
            .into_iter()
            .map(|profile| {
                HashMap::from([
                    ("Profile".to_owned(), Value::from(profile.to_owned())),
                    ("Driver".to_owned(), Value::from("placeholder".to_owned())),
                ])
            })
            .collect()
    }

    #[zbus(property)]
    fn performance_degraded(&self) -> String {
        String::new()
    }

    #[zbus(property)]
    fn actions(&self) -> Vec<String> {
        Vec::new()
    }
}

struct FakeManager {
    log: CallLog,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeManager {
    fn power_off(&self, interactive: bool) {
        self.log.push(format!("PowerOff({interactive})"));
    }

    fn reboot(&self, interactive: bool) {
        self.log.push(format!("Reboot({interactive})"));
    }

    fn suspend(&self, interactive: bool) {
        self.log.push(format!("Suspend({interactive})"));
    }
}

#[test]
fn the_profile_and_logind_actions_reach_the_daemons() {
    let Some(system) = private_bus("power") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let active = Arc::new(Mutex::new("balanced".to_owned()));
    let _profiles = fake_service(
        &system,
        Some("org.freedesktop.UPower.PowerProfiles"),
        |connection| {
            connection
                .object_server()
                .at(
                    "/org/freedesktop/UPower/PowerProfiles",
                    FakeProfiles {
                        active: active.clone(),
                        log: log.clone(),
                    },
                )
                .unwrap();
        },
    );
    let _logind = fake_service(&system, Some("org.freedesktop.login1"), |connection| {
        connection
            .object_server()
            .at("/org/freedesktop/login1", FakeManager { log: log.clone() })
            .unwrap();
    });
    let power = Power::headless();
    // The adapter as `connect` binds it, on the private bus.
    *power.backend.borrow_mut() = Backend::System {
        bus: None,
        profiles: None,
        logind: None,
    };
    run(&event_loop, async {
        let bus = system.connect().await.unwrap();
        Power::start(Rc::downgrade(&power), &bus).await;
        until(|| power.profiles_available.get()).await;
        assert_eq!(power.profile.get(), PowerProfile::Balanced);
        power.set_profile(PowerProfile::PowerSaver);
        until(|| log.contains("ActiveProfile=power-saver")).await;
        until(|| power.profile.get() == PowerProfile::PowerSaver).await;
        power.run(PowerAction::PowerOff);
        power.run(PowerAction::Reboot);
        power.run(PowerAction::Suspend);
        until(|| log.all().len() >= 4).await;
    });
    assert_eq!(
        log.all(),
        [
            "ActiveProfile=power-saver",
            "PowerOff(true)",
            "Reboot(true)",
            "Suspend(true)"
        ]
    );
    assert!(power.recorded().is_empty());
}
