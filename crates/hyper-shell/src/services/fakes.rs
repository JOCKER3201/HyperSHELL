// hyper-shell, no QML counterpart: what the adapters' tests share: private buses standing in for the session and
// system buses (`hypertk_dbus::testing::PrivateBus`), fake services as zbus blocking connections serving interfaces
// written from the services' interface descriptions, a log of the calls they get, and bounded waits on the test
// thread's event loop.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hypertk::core::EventLoop;
use hypertk_dbus::testing::PrivateBus;

/// The calls a fake service received, as text, in order (fakes run on zbus's threads).
#[derive(Clone, Default)]
pub(crate) struct CallLog(Arc<Mutex<Vec<String>>>);

impl CallLog {
    pub(crate) fn push(&self, call: impl Into<String>) {
        self.0.lock().unwrap().push(call.into());
    }

    pub(crate) fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    pub(crate) fn contains(&self, call: &str) -> bool {
        self.0.lock().unwrap().iter().any(|entry| entry == call)
    }
}

/// A private bus, or `None` (the test prints "skipped" and passes) without dbus-daemon.
pub(crate) fn private_bus(tag: &str) -> Option<PrivateBus> {
    PrivateBus::start(tag)
}

/// A fake service's connection on `bus` owning `name` (when given), serving `serve`'s objects.
pub(crate) fn fake_service(
    bus: &PrivateBus,
    name: Option<&str>,
    serve: impl FnOnce(&zbus::blocking::Connection),
) -> zbus::blocking::Connection {
    let connection = bus.blocking_connection().expect("a fake's connection");
    serve(&connection);
    if let Some(name) = name {
        connection.request_name(name).expect("the fake's name");
    }
    connection
}

/// Runs `future` on the loop, failing after 20 s.
pub(crate) fn run<F: Future>(event_loop: &EventLoop, future: F) -> F::Output {
    let bounded = futures_lite::future::or(async { Some(future.await) }, async {
        hypertk::core::sleep(Duration::from_secs(20)).await;
        None
    });
    event_loop
        .block_on(bounded)
        .expect("the loop runs")
        .expect("the test timed out")
}

/// Waits until `done` holds (the surrounding `run` bounds the wait).
pub(crate) async fn until(done: impl Fn() -> bool) {
    while !done() {
        hypertk::core::sleep(Duration::from_millis(5)).await;
    }
}

pub(crate) mod bluez;
pub(crate) mod nm;
pub(crate) mod polkit;
