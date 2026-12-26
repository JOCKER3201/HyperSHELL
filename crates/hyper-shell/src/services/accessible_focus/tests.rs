// hyper-shell, no QML counterpart: the tests of the accessible focus adapter: the headless backend, and the binding to
// hypertk-a11y's focus tracker against a fake accessibility stack on two private buses (the session bus with
// `org.a11y.Bus`, the accessibility bus with the registry and an application). Expected values from the AT-SPI2 D-Bus
// interfaces as the atspi crate's proxies restate them (`org.a11y.Bus.GetAddress`, `org.a11y.Status.IsEnabled`,
// `org.a11y.atspi.Registry.RegisterEvent(s)`, `Accessible.GetRole/GetState/GetInterfaces/GetApplication`, the
// `Event.Object` `StateChanged` signal `(siiva{sv})`, AT-SPI's role 79 entry and states 7 editable, 12 focused, 26
// single line), docs/api/hypertk-a11y.md section 4 (what the shell maps) and the QML runtime's `AccessibleFocus`
// (`available` once registered), never from the adapter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use hypertk_dbus::zvariant::{OwnedObjectPath, Value};

use super::*;
use crate::services::fakes::{CallLog, private_bus, run, until};

#[test]
fn a_headless_adapter_takes_the_fed_focus() {
    let focus = AccessibleFocus::headless();
    assert!(focus.available.get());
    let changes = Rc::new(std::cell::Cell::new(0));
    let _changed = {
        let changes = changes.clone();
        focus
            .focus_changed
            .connect(move |()| changes.set(changes.get() + 1))
    };
    focus.feed_focus(
        ":1.5",
        "/org/a11y/atspi/accessible/7",
        "entry",
        true,
        false,
        false,
    );
    assert_eq!(changes.get(), 1);
    assert_eq!(focus.role.get(), "entry");
    assert!(focus.editable_focused.get());
    focus.feed_focus_lost();
    assert!(!focus.editable_focused.get());
}

const FIELD_PATH: &str = "/org/a11y/atspi/accessible/field";
const ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";

/// AT-SPI's state bits (`AtspiStateType`): editable 7, enabled 8, focusable 11, focused 12, single line 26.
const FIELD_STATES: u32 = (1 << 7) | (1 << 8) | (1 << 11) | (1 << 12) | (1 << 26);

/// The session bus's `org.a11y.Bus` and `org.a11y.Status`.
struct FakeA11yBus {
    address: String,
}

#[zbus::interface(name = "org.a11y.Bus")]
impl FakeA11yBus {
    fn get_address(&self) -> String {
        self.address.clone()
    }
}

struct FakeStatus {
    enabled: Arc<Mutex<bool>>,
}

#[zbus::interface(name = "org.a11y.Status")]
impl FakeStatus {
    #[zbus(property)]
    fn is_enabled(&self) -> bool {
        *self.enabled.lock().unwrap()
    }

    #[zbus(property)]
    fn set_is_enabled(&mut self, enabled: bool) {
        *self.enabled.lock().unwrap() = enabled;
    }

    #[zbus(property)]
    fn screen_reader_enabled(&self) -> bool {
        false
    }
}

/// The accessibility bus's registry.
struct FakeRegistry {
    log: CallLog,
}

#[zbus::interface(name = "org.a11y.atspi.Registry")]
impl FakeRegistry {
    fn register_event(&self, event: String) {
        self.log.push(format!("RegisterEvent({event})"));
    }

    fn deregister_event(&self, event: String) {
        self.log.push(format!("DeregisterEvent({event})"));
    }
}

/// The application's focused text field.
struct FakeField {
    application: String,
}

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl FakeField {
    #[zbus(property)]
    fn name(&self) -> String {
        "Search".to_owned()
    }

    fn get_role(&self) -> u32 {
        79
    }

    fn get_state(&self) -> Vec<u32> {
        vec![FIELD_STATES, 0]
    }

    fn get_interfaces(&self) -> Vec<String> {
        vec!["org.a11y.atspi.Accessible".to_owned()]
    }

    fn get_application(&self) -> (String, OwnedObjectPath) {
        (
            self.application.clone(),
            OwnedObjectPath::try_from(ROOT_PATH).unwrap(),
        )
    }
}

/// The application's root object.
struct FakeRoot;

#[zbus::interface(name = "org.a11y.atspi.Accessible")]
impl FakeRoot {
    #[zbus(property)]
    fn name(&self) -> String {
        "fake-application".to_owned()
    }

    fn get_role(&self) -> u32 {
        75
    }

    fn get_state(&self) -> Vec<u32> {
        vec![0, 0]
    }

    fn get_interfaces(&self) -> Vec<String> {
        vec![
            "org.a11y.atspi.Accessible".to_owned(),
            "org.a11y.atspi.Application".to_owned(),
        ]
    }
}

struct FakeApplication;

#[zbus::interface(name = "org.a11y.atspi.Application")]
impl FakeApplication {
    #[zbus(property)]
    fn toolkit_name(&self) -> String {
        "fake-toolkit".to_owned()
    }
}

/// `StateChanged("focused", focused, 0, <0>, {})` of the field.
fn focus_event(application: &zbus::blocking::Connection, focused: bool) {
    application
        .emit_signal(
            None::<&str>,
            FIELD_PATH,
            "org.a11y.atspi.Event.Object",
            "StateChanged",
            &(
                "focused",
                i32::from(focused),
                0i32,
                Value::from(0i32),
                HashMap::<String, Value<'_>>::new(),
            ),
        )
        .unwrap();
}

#[test]
fn the_focused_field_of_an_application_reaches_the_props() {
    let (Some(session), Some(accessibility)) = (private_bus("a11ysess"), private_bus("a11ybus"))
    else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let enabled = Arc::new(Mutex::new(false));
    let _a11y_bus = zbus::blocking::connection::Builder::address(session.address())
        .unwrap()
        .serve_at(
            "/org/a11y/bus",
            FakeA11yBus {
                address: accessibility.address().to_owned(),
            },
        )
        .unwrap()
        .serve_at(
            "/org/a11y/bus",
            FakeStatus {
                enabled: enabled.clone(),
            },
        )
        .unwrap()
        .name("org.a11y.Bus")
        .unwrap()
        .build()
        .unwrap();
    let _registry = zbus::blocking::connection::Builder::address(accessibility.address())
        .unwrap()
        .serve_at(
            "/org/a11y/atspi/registry",
            FakeRegistry { log: log.clone() },
        )
        .unwrap()
        .name("org.a11y.atspi.Registry")
        .unwrap()
        .build()
        .unwrap();
    let application = accessibility.blocking_connection().unwrap();
    let application_name = application.unique_name().unwrap().to_string();
    application
        .object_server()
        .at(
            FIELD_PATH,
            FakeField {
                application: application_name.clone(),
            },
        )
        .unwrap();
    application.object_server().at(ROOT_PATH, FakeRoot).unwrap();
    application
        .object_server()
        .at(ROOT_PATH, FakeApplication)
        .unwrap();

    // The adapter as `connect` binds it (without an App), following objects of this process (the fake application).
    let focus = AccessibleFocus::with_backend(
        Backend::Service {
            event_loop: event_loop.clone(),
            tracker: RefCell::new(TrackerSlot::Connecting),
            _enabled: RefCell::new(None),
        },
        false,
    );
    assert!(!focus.available.get());
    let events: Rc<RefCell<Vec<&str>>> = Rc::default();
    let _subscriptions = {
        let (a, b, c) = (events.clone(), events.clone(), events.clone());
        [
            focus
                .focus_changed
                .connect(move |()| a.borrow_mut().push("focus changed")),
            focus
                .caret_moved
                .connect(move |()| b.borrow_mut().push("caret moved")),
            focus
                .focus_lost
                .connect(move |()| c.borrow_mut().push("focus lost")),
        ]
    };
    focus.enabled.set(true);
    run(&event_loop, async {
        let bus = session.connect().await.unwrap();
        focus.start_with(
            Ok(bus),
            FocusOptions {
                turn_on_accessibility: true,
                ignore_own_process: false,
            },
        );
        until(|| focus.available.get()).await;
        assert!(log.contains("RegisterEvent(object:state-changed:focused)"));
        assert!(*enabled.lock().unwrap(), "accessibility was turned on");

        focus_event(&application, true);
        until(|| !events.borrow().is_empty()).await;
        assert_eq!(focus.sender.get(), application_name);
        assert_eq!(focus.object_path.get(), FIELD_PATH);
        assert_eq!(focus.role.get(), "entry");
        assert!(focus.editable_focused.get());
        assert!(!focus.password.get());
        assert!(!focus.multiline.get());

        focus_event(&application, false);
        until(|| events.borrow().len() >= 2).await;
        assert!(!focus.editable_focused.get());

        // Disabling deregisters the events and leaves the bus.
        focus.apply_enabled(false);
        until(|| !focus.available.get()).await;
        until(|| log.contains("DeregisterEvent(object:state-changed:focused)")).await;
    });
    assert_eq!(*events.borrow(), ["focus changed", "focus lost"]);
}
