// hyper-shell, no QML counterpart: the tests of the Notifications adapter: headless sources, and the server on a
// private session bus with a client calling it as the Desktop Notifications Specification 1.2 describes
// (`Notify(app_name, replaces_id, app_icon, summary, body, actions, hints, expire_timeout) → id`,
// `CloseNotification(id)`, the `NotificationClosed(id, reason)` signal: 1 expired, 2 dismissed, 3 closed by the call).

use std::cell::RefCell;
use std::collections::HashMap;

use hypertk_dbus::zvariant::Value;

use super::*;
use crate::services::fakes::{private_bus, run, until};

#[test]
fn a_headless_source_records_its_requests() {
    let source = NotificationSource::headless(7, "App", "", "", "Title", "Body", 1, false);
    source.invoke("default");
    source.dismiss();
    source.expire();
    assert_eq!(source.recorded(), ["invoke default", "dismiss", "expire"]);
}

#[test]
fn the_server_announces_notification_stores_capabilities() {
    let options = server_options();
    assert_eq!(
        options.capabilities.to_list(),
        [
            "body",
            "body-markup",
            "body-hyperlinks",
            "actions",
            "icon-static",
            "persistence"
        ]
    );
    assert_eq!(options.info.spec_version, "1.2");
}

/// `Notify` from a client connection (on a worker thread: the loop runs on this one).
fn notify(
    client: &zbus::blocking::Connection,
    replaces: u32,
    summary: &str,
    actions: &[&str],
    urgency: u8,
) -> std::thread::JoinHandle<u32> {
    let client = client.clone();
    let summary = summary.to_owned();
    let actions: Vec<String> = actions.iter().map(|action| (*action).to_owned()).collect();
    std::thread::spawn(move || {
        let hints: HashMap<&str, Value<'_>> = HashMap::from([
            ("urgency", Value::from(urgency)),
            ("desktop-entry", Value::from("org.example.App")),
        ]);
        let reply = client
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "App",
                    replaces,
                    "app-icon",
                    summary.as_str(),
                    "Body <b>bold</b>",
                    actions,
                    hints,
                    -1i32,
                ),
            )
            .expect("Notify");
        reply.body().deserialize::<u32>().expect("the id")
    })
}

fn close(client: &zbus::blocking::Connection, id: u32) -> std::thread::JoinHandle<()> {
    let client = client.clone();
    std::thread::spawn(move || {
        client
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "CloseNotification",
                &(id,),
            )
            .expect("CloseNotification");
    })
}

#[test]
fn notify_replace_and_close_reach_the_sources() {
    let Some(session) = private_bus("notify") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let client = session.blocking_connection().unwrap();
    let notifications = Notifications::headless();
    let arrived: Rc<RefCell<Vec<Rc<NotificationSource>>>> = Rc::default();
    {
        let arrived = arrived.clone();
        notifications
            .arrived
            .connect(move |source| arrived.borrow_mut().push(source.clone()))
            .detach();
    }
    let closed = Rc::new(std::cell::Cell::new(0));
    run(&event_loop, async {
        let bus = session.connect().await.unwrap();
        Notifications::start(Rc::downgrade(&notifications), &bus).await;
        until(|| notifications.serving.get()).await;
        let first = notify(
            &client,
            0,
            "Hello",
            &["default", "Open", "reply", "Reply"],
            2,
        );
        until(|| first.is_finished()).await;
        let id = first.join().unwrap();
        until(|| arrived.borrow().len() == 1).await;
        let source = arrived.borrow()[0].clone();
        assert_eq!(source.id, id);
        assert_eq!(source.app_name, "App");
        assert_eq!(source.app_icon, "app-icon");
        assert_eq!(source.desktop_entry, "org.example.App");
        assert_eq!(source.summary.get(), "Hello");
        assert_eq!(source.body.get(), "Body <b>bold</b>");
        assert_eq!(source.urgency.get(), 2);
        assert!(!source.last_generation);
        assert_eq!(
            source.actions.get(),
            [
                NotificationAction {
                    identifier: "default".into(),
                    text: "Open".into()
                },
                NotificationAction {
                    identifier: "reply".into(),
                    text: "Reply".into()
                }
            ]
        );
        {
            let closed = closed.clone();
            source
                .closed
                .connect(move |()| closed.set(closed.get() + 1))
                .detach();
        }
        // A replacement under the live id keeps the source and changes its props.
        let second = notify(&client, id, "Hello again", &[], 1);
        until(|| second.is_finished()).await;
        assert_eq!(second.join().unwrap(), id);
        until(|| source.summary.get() == "Hello again").await;
        assert_eq!(arrived.borrow().len(), 1);
        assert_eq!(source.urgency.get(), 1);
        assert!(source.actions.get().is_empty());
        // Closed by its app.
        let closing = close(&client, id);
        until(|| closing.is_finished()).await;
        until(|| closed.get() == 1).await;
        // Dismissed by the user: the server closes it (reason 2) and the source says so once.
        let third = notify(&client, 0, "Third", &[], 1);
        until(|| third.is_finished()).await;
        let third_id = third.join().unwrap();
        until(|| arrived.borrow().len() == 2).await;
        let third_source = arrived.borrow()[1].clone();
        assert_eq!(third_source.id, third_id);
        let third_closed = Rc::new(std::cell::Cell::new(0));
        {
            let third_closed = third_closed.clone();
            third_source
                .closed
                .connect(move |()| third_closed.set(third_closed.get() + 1))
                .detach();
        }
        third_source.dismiss();
        until(|| third_closed.get() == 1).await;
        assert!(!notifications.open_ids().contains(&third_id));
    });
    assert_eq!(closed.get(), 1);
}
