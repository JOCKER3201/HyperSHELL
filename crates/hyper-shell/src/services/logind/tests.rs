// hyper-shell, no QML counterpart: the tests of the logind adapter: headless requests, and against a fake logind
// manager and session on a private bus standing in for the system bus. Expected calls and signals from
// org.freedesktop.login1(5) (the manager's `GetSession(s) → o`, `Inhibit(ssss) → h` and `PrepareForSleep(b)`; the
// session's `Lock`/`Unlock` signals, `SetLockedHint(b)`, `SetIdleHint(b)` and its properties) and docs/SHELL-P4.md
// section 7 (the inhibitor's who and why), never from the adapter.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex};

use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zvariant::{self, OwnedObjectPath, Value};

use super::*;
use crate::services::fakes::{CallLog, private_bus, run, until};

const SESSION_PATH: &str = "/org/freedesktop/login1/session/_3c7";
const LOGIN1_PATH: &str = "/org/freedesktop/login1";

#[test]
fn a_headless_adapter_records_its_requests() {
    let logind = LogindSession::headless();
    logind.set_locked_hint(true);
    logind.set_idle_hint(false);
    logind.hold_sleep_delay(true);
    logind.hold_sleep_delay(true);
    assert!(logind.sleep_delay_held.get());
    logind.hold_sleep_delay(false);
    assert_eq!(
        logind.recorded(),
        [
            "SetLockedHint true",
            "SetIdleHint false",
            "SleepDelay true",
            "SleepDelay false"
        ]
    );
    let locks = Rc::new(std::cell::Cell::new(0));
    let _lock = {
        let locks = locks.clone();
        logind
            .lock_requested
            .connect(move |()| locks.set(locks.get() + 1))
    };
    logind.feed_lock();
    assert_eq!(locks.get(), 1);
}

#[test]
fn without_a_session_nothing_happens() {
    let logind = LogindSession::with_backend(Backend::None);
    logind.set_locked_hint(true);
    logind.set_idle_hint(true);
    logind.hold_sleep_delay(true);
    assert!(!logind.sleep_delay_held.get());
    assert!(!logind.connected.get());
    assert!(logind.recorded().is_empty());
}

/// What the fake answers and keeps.
#[derive(Default)]
struct State {
    log: CallLog,
    locked: Mutex<bool>,
    idle: Mutex<bool>,
    /// The read ends of the pipes handed out by `Inhibit`.
    pipes: Mutex<Vec<OwnedFd>>,
}

struct FakeManager {
    state: Arc<State>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeManager {
    #[zbus(name = "GetSession")]
    fn get_session(&self, id: String) -> zbus::fdo::Result<OwnedObjectPath> {
        self.state.log.push(format!("GetSession({id})"));
        if id == "c7" {
            Ok(OwnedObjectPath::try_from(SESSION_PATH).unwrap())
        } else {
            Err(zbus::fdo::Error::Failed(format!("no session {id}")))
        }
    }

    #[zbus(name = "CanPowerOff")]
    fn can_power_off(&self) -> String {
        "yes".to_owned()
    }

    #[zbus(name = "CanReboot")]
    fn can_reboot(&self) -> String {
        "yes".to_owned()
    }

    #[zbus(name = "CanSuspend")]
    fn can_suspend(&self) -> String {
        "yes".to_owned()
    }

    #[zbus(name = "CanHibernate")]
    fn can_hibernate(&self) -> String {
        "no".to_owned()
    }

    #[zbus(name = "CanHybridSleep")]
    fn can_hybrid_sleep(&self) -> String {
        "no".to_owned()
    }

    #[zbus(name = "CanSuspendThenHibernate")]
    fn can_suspend_then_hibernate(&self) -> String {
        "no".to_owned()
    }

    #[zbus(name = "Inhibit")]
    fn inhibit(
        &self,
        what: String,
        who: String,
        why: String,
        mode: String,
    ) -> zbus::fdo::Result<zvariant::OwnedFd> {
        self.state
            .log
            .push(format!("Inhibit({what},{who},{why},{mode})"));
        let (read, write) =
            rustix::pipe::pipe().map_err(|error| zbus::fdo::Error::Failed(error.to_string()))?;
        self.state.pipes.lock().unwrap().push(read);
        Ok(zvariant::OwnedFd::from(write))
    }
}

struct FakeSession {
    state: Arc<State>,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl FakeSession {
    #[zbus(property)]
    fn id(&self) -> String {
        "c7".to_owned()
    }

    #[zbus(property)]
    fn name(&self) -> String {
        "tester".to_owned()
    }

    #[zbus(property)]
    fn user(&self) -> (u32, OwnedObjectPath) {
        (
            1234,
            OwnedObjectPath::try_from("/org/freedesktop/login1/user/_1234").unwrap(),
        )
    }

    #[zbus(property)]
    fn seat(&self) -> (String, OwnedObjectPath) {
        (
            "seat0".to_owned(),
            OwnedObjectPath::try_from("/org/freedesktop/login1/seat/seat0").unwrap(),
        )
    }

    #[zbus(property)]
    fn class(&self) -> String {
        "user".to_owned()
    }

    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "wayland".to_owned()
    }

    #[zbus(property)]
    fn state(&self) -> String {
        "active".to_owned()
    }

    #[zbus(property)]
    fn active(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn locked_hint(&self) -> bool {
        *self.state.locked.lock().unwrap()
    }

    #[zbus(property)]
    fn idle_hint(&self) -> bool {
        *self.state.idle.lock().unwrap()
    }

    #[zbus(property)]
    fn idle_since_hint_monotonic(&self) -> u64 {
        0
    }

    #[zbus(name = "SetLockedHint")]
    fn set_locked_hint(&self, locked: bool) {
        self.state.log.push(format!("SetLockedHint({locked})"));
    }

    #[zbus(name = "SetIdleHint")]
    fn set_idle_hint(&self, idle: bool) {
        self.state.log.push(format!("SetIdleHint({idle})"));
    }
}

fn fake_logind(daemon: &PrivateBus, state: &Arc<State>) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::address(daemon.address())
        .unwrap()
        .serve_at(
            LOGIN1_PATH,
            FakeManager {
                state: state.clone(),
            },
        )
        .unwrap()
        .serve_at(
            SESSION_PATH,
            FakeSession {
                state: state.clone(),
            },
        )
        .unwrap()
        .name("org.freedesktop.login1")
        .unwrap()
        .build()
        .unwrap()
}

fn emit<B: serde::Serialize + zvariant::DynamicType>(
    connection: &zbus::blocking::Connection,
    path: &str,
    interface: &str,
    member: &str,
    body: &B,
) {
    connection
        .emit_signal(None::<&str>, path, interface, member, body)
        .unwrap();
}

/// Whether every write end of a pipe is closed (its read end sees the end of the file).
fn writers_gone(read: &OwnedFd) -> bool {
    let mut fds = [rustix::event::PollFd::new(
        read,
        rustix::event::PollFlags::IN,
    )];
    let now = rustix::event::Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    if rustix::event::poll(&mut fds, Some(&now)).unwrap() == 0 {
        return false;
    }
    let mut byte = [0u8; 1];
    rustix::io::read(read, &mut byte).is_ok_and(|count| count == 0)
}

#[test]
fn the_session_its_signals_hints_and_sleep_delay_go_through_logind() {
    let Some(system) = private_bus("logind") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let state = Arc::new(State::default());
    let fake = fake_logind(&system, &state);
    let logind = LogindSession::service();
    let events: Rc<RefCell<Vec<String>>> = Rc::default();
    let _subscriptions = {
        let (a, b, c) = (events.clone(), events.clone(), events.clone());
        [
            logind
                .lock_requested
                .connect(move |()| a.borrow_mut().push("lock".to_owned())),
            logind
                .unlock_requested
                .connect(move |()| b.borrow_mut().push("unlock".to_owned())),
            logind
                .prepare_for_sleep
                .connect(move |start| c.borrow_mut().push(format!("sleep {start}"))),
        ]
    };
    // A hint asked for before the session is known is sent once it is.
    logind.set_idle_hint(true);
    run(&event_loop, async {
        let bus = system.connect().await.unwrap();
        LogindSession::start(Rc::downgrade(&logind), &bus, "c7").await;
        assert!(state.log.contains("GetSession(c7)"));
        assert!(logind.connected.get());
        assert_eq!(logind.session_path.get(), SESSION_PATH);
        until(|| state.log.contains("SetIdleHint(true)")).await;

        logind.set_locked_hint(true);
        until(|| state.log.contains("SetLockedHint(true)")).await;

        // The session's properties follow logind's PropertiesChanged.
        *state.locked.lock().unwrap() = true;
        let changed = std::collections::HashMap::from([("LockedHint", Value::from(true))]);
        emit(
            &fake,
            SESSION_PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(
                "org.freedesktop.login1.Session",
                changed,
                Vec::<&str>::new(),
            ),
        );
        until(|| logind.locked_hint.get()).await;

        // The session's Lock and Unlock, the manager's PrepareForSleep, in logind's order.
        emit(
            &fake,
            SESSION_PATH,
            "org.freedesktop.login1.Session",
            "Lock",
            &(),
        );
        emit(
            &fake,
            SESSION_PATH,
            "org.freedesktop.login1.Session",
            "Unlock",
            &(),
        );
        emit(
            &fake,
            LOGIN1_PATH,
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            &(true,),
        );
        until(|| events.borrow().len() >= 3).await;

        // The sleep delay: one delay inhibitor of sleep, held until released.
        logind.hold_sleep_delay(true);
        logind.hold_sleep_delay(true);
        until(|| logind.sleep_delay_held.get()).await;
        assert_eq!(
            state
                .log
                .all()
                .iter()
                .filter(|call| call.starts_with("Inhibit("))
                .count(),
            1
        );
        assert!(
            state.log.contains(
                "Inhibit(sleep,hyper-shell,The lock screen comes up before sleeping,delay)"
            )
        );
        let pipe_closed = || writers_gone(&state.pipes.lock().unwrap()[0]);
        assert!(!pipe_closed(), "the inhibitor holds its descriptor");
        logind.hold_sleep_delay(false);
        assert!(!logind.sleep_delay_held.get());
        until(pipe_closed).await;
    });
    assert_eq!(*events.borrow(), ["lock", "unlock", "sleep true"]);
}

#[test]
fn a_release_before_logind_answers_drops_the_inhibitor() {
    let Some(system) = private_bus("logindr") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let state = Arc::new(State::default());
    let _fake = fake_logind(&system, &state);
    let logind = LogindSession::service();
    run(&event_loop, async {
        let bus = system.connect().await.unwrap();
        LogindSession::start(Rc::downgrade(&logind), &bus, "c7").await;
        logind.hold_sleep_delay(true);
        logind.hold_sleep_delay(false);
        until(|| !state.pipes.lock().unwrap().is_empty()).await;
        let pipe_closed = || writers_gone(&state.pipes.lock().unwrap()[0]);
        until(pipe_closed).await;
        assert!(!logind.sleep_delay_held.get());
    });
}
