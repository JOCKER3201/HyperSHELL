// hyper-shell, no QML counterpart: the tests of the idle policy's system side against a fake UPower and a fake logind on
// a private bus standing in for the system bus. The fakes are written from UPower's interface description
// (org.freedesktop.UPower.xml: `OnBattery`, `EnumerateDevices`) and from org.freedesktop.login1(5) (the manager's
// `BlockInhibited` property, `Suspend(b)`, `Hibernate(b)`, `SuspendThenHibernate(b)`, `HybridSleep(b)`,
// `GetSession(s)`; the session's `Id`, `IdleHint` and `SetIdleHint(b)`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use zbus::zvariant::{OwnedObjectPath, Value};

use super::*;
use crate::services::fakes::{CallLog, fake_service, private_bus, run, until};

const SESSION_PATH: &str = "/org/freedesktop/login1/session/_31";

#[test]
fn block_inhibited_is_a_colon_separated_list() {
    assert!(blocks("sleep:idle", "idle"));
    assert!(blocks("sleep:idle", "sleep"));
    assert!(blocks("idle", "idle"));
    assert!(!blocks("sleep:idle", "shutdown"));
    assert!(!blocks("handle-lid-switch", "idle"));
    assert!(!blocks("", "idle"));
    assert!(!blocks("sleep:idle-ish", "idle"));
}

#[test]
fn a_headless_system_records_its_requests() {
    let system = IdleSystem::headless();
    assert!(!system.on_battery.get());
    assert!(!system.idle_blocked.get());
    assert!(!system.sleep_blocked.get());
    for action in SuspendAction::ALL {
        system.suspend(action);
    }
    system.set_idle_hint(true);
    system.set_idle_hint(false);
    assert_eq!(
        system.take_recorded(),
        [
            "suspend suspend",
            "suspend hibernate",
            "suspend suspend-then-hibernate",
            "suspend hybrid-sleep",
            "idle-hint true",
            "idle-hint false"
        ]
    );
    assert!(system.take_recorded().is_empty());
}

struct FakeUPower {
    on_battery: Arc<Mutex<bool>>,
}

#[zbus::interface(name = "org.freedesktop.UPower")]
impl FakeUPower {
    #[zbus(name = "EnumerateDevices")]
    fn enumerate_devices(&self) -> Vec<OwnedObjectPath> {
        Vec::new()
    }

    #[zbus(property, name = "OnBattery")]
    fn on_battery(&self) -> bool {
        *self.on_battery.lock().unwrap()
    }
}

struct FakeManager {
    block_inhibited: Arc<Mutex<String>>,
    log: CallLog,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeManager {
    #[zbus(property, name = "BlockInhibited")]
    fn block_inhibited(&self) -> String {
        self.block_inhibited.lock().unwrap().clone()
    }

    fn suspend(&self, interactive: bool) {
        self.log.push(format!("Suspend({interactive})"));
    }

    fn hibernate(&self, interactive: bool) {
        self.log.push(format!("Hibernate({interactive})"));
    }

    fn suspend_then_hibernate(&self, interactive: bool) {
        self.log
            .push(format!("SuspendThenHibernate({interactive})"));
    }

    fn hybrid_sleep(&self, interactive: bool) {
        self.log.push(format!("HybridSleep({interactive})"));
    }

    fn get_session(&self, id: String) -> zbus::fdo::Result<OwnedObjectPath> {
        if id == "1" {
            Ok(OwnedObjectPath::try_from(SESSION_PATH).unwrap())
        } else {
            Err(zbus::fdo::Error::Failed(format!("No session '{id}' known")))
        }
    }
}

struct FakeSession {
    log: CallLog,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property, name = "Id")]
    fn id(&self) -> String {
        "1".to_owned()
    }

    #[zbus(property, name = "Active")]
    fn active(&self) -> bool {
        true
    }

    #[zbus(property, name = "IdleHint")]
    fn idle_hint(&self) -> bool {
        false
    }

    fn set_idle_hint(&self, idle: bool) {
        self.log.push(format!("SetIdleHint({idle})"));
    }
}

/// `PropertiesChanged` from a fake's connection (its getters already return the new value).
fn announce(
    connection: &zbus::blocking::Connection,
    path: &str,
    interface: &str,
    name: &str,
    value: Value<'_>,
) {
    let changed: HashMap<&str, Value<'_>> = [(name, value)].into_iter().collect();
    connection
        .emit_signal(
            None::<&str>,
            path,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(interface, changed, Vec::<&str>::new()),
        )
        .unwrap();
}

#[test]
fn upower_and_logind_reach_the_props_and_the_requests_reach_logind() {
    let Some(bus) = private_bus("idlesys") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let on_battery = Arc::new(Mutex::new(false));
    let block = Arc::new(Mutex::new("handle-lid-switch".to_owned()));
    let upower = fake_service(&bus, Some("org.freedesktop.UPower"), |connection| {
        connection
            .object_server()
            .at(
                "/org/freedesktop/UPower",
                FakeUPower {
                    on_battery: on_battery.clone(),
                },
            )
            .unwrap();
    });
    let logind = fake_service(&bus, Some("org.freedesktop.login1"), |connection| {
        connection
            .object_server()
            .at(
                LOGIN1_PATH,
                FakeManager {
                    block_inhibited: block.clone(),
                    log: log.clone(),
                },
            )
            .unwrap();
        connection
            .object_server()
            .at(SESSION_PATH, FakeSession { log: log.clone() })
            .unwrap();
    });
    run(&event_loop, async {
        let system_bus = bus.connect().await.unwrap();
        let system = IdleSystem::connect(system_bus, Some("1"));
        until(|| system.has_logind()).await;
        assert!(!system.on_battery.get());
        assert!(!system.idle_blocked.get());
        assert!(!system.sleep_blocked.get());

        // OnBattery follows UPower.
        *on_battery.lock().unwrap() = true;
        announce(
            &upower,
            "/org/freedesktop/UPower",
            "org.freedesktop.UPower",
            "OnBattery",
            true.into(),
        );
        until(|| system.on_battery.get()).await;
        *on_battery.lock().unwrap() = false;
        announce(
            &upower,
            "/org/freedesktop/UPower",
            "org.freedesktop.UPower",
            "OnBattery",
            false.into(),
        );
        until(|| !system.on_battery.get()).await;

        // BlockInhibited: idle, then sleep and idle, then nothing.
        let set_block = |text: &str| {
            *block.lock().unwrap() = text.to_owned();
            announce(&logind, LOGIN1_PATH, MANAGER, "BlockInhibited", text.into());
        };
        set_block("idle");
        until(|| system.idle_blocked.get()).await;
        assert!(!system.sleep_blocked.get());
        set_block("sleep:idle");
        until(|| system.sleep_blocked.get()).await;
        assert!(system.idle_blocked.get());
        set_block("shutdown");
        until(|| !system.sleep_blocked.get() && !system.idle_blocked.get()).await;

        // The suspend actions, non-interactive, and the session's idle hint.
        for action in SuspendAction::ALL {
            system.suspend(action);
        }
        system.set_idle_hint(true);
        until(|| log.all().len() >= 5).await;
        assert!(system.take_recorded().is_empty());
    });
    let calls = log.all();
    for call in [
        "Suspend(false)",
        "Hibernate(false)",
        "SuspendThenHibernate(false)",
        "HybridSleep(false)",
        "SetIdleHint(true)",
    ] {
        assert!(
            calls.iter().any(|logged| logged == call),
            "{call} in {calls:?}"
        );
    }
}

#[test]
fn without_a_session_the_manager_is_called_and_no_idle_hint_is_sent() {
    let Some(bus) = private_bus("idlesys2") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let block = Arc::new(Mutex::new("sleep".to_owned()));
    let _logind = fake_service(&bus, Some("org.freedesktop.login1"), |connection| {
        connection
            .object_server()
            .at(
                LOGIN1_PATH,
                FakeManager {
                    block_inhibited: block.clone(),
                    log: log.clone(),
                },
            )
            .unwrap();
    });
    run(&event_loop, async {
        let system_bus = bus.connect().await.unwrap();
        // No UPower on this bus: on AC.
        let system = IdleSystem::connect(system_bus, None);
        until(|| system.sleep_blocked.get()).await;
        assert!(!system.on_battery.get());
        system.set_idle_hint(true);
        system.suspend(SuspendAction::Hibernate);
        until(|| !log.all().is_empty()).await;
        hypertk::core::sleep(std::time::Duration::from_millis(100)).await;
    });
    assert_eq!(log.all(), ["Hibernate(false)"]);
}
