// hyper-shell, no QML counterpart: the tests of the org.freedesktop.ScreenSaver listener on a private session bus with
// zbus clients; the expectations are DMS's screensaver.go (cookies from 1, InvalidArgs for empty arguments, cookie 0
// for audio-only reasons, the application's name shortened, peers that leave losing their inhibitors, do-not-queue)
// and the freedesktop interface's methods and signal.

use std::time::Duration;

use super::*;
use crate::services::fakes::{private_bus, run, until};

#[test]
fn application_names_are_shortened_as_dms_does() {
    assert_eq!(app_name("/usr/bin/firefox"), "firefox");
    assert_eq!(app_name("org.mozilla.firefox"), "org.mozilla.firefox");
    assert_eq!(app_name("applications/mpv.desktop"), "mpv.desktop");
    assert_eq!(app_name("firefox"), "firefox");
    // A trailing slash is not stripped by the first rule; `filepath.Base` drops it.
    assert_eq!(app_name("dir/app/"), "app");
}

#[test]
fn audio_only_reasons() {
    assert!(audio_only("Playing audio"));
    assert!(audio_only("AUDIO stream"));
    assert!(!audio_only("Playing video"));
    assert!(!audio_only("audio and video"));
    assert!(!audio_only("presentation"));
}

#[test]
fn a_headless_service_serves_nothing() {
    let service = ScreenSaverService::headless();
    assert!(service.claimed.get().is_empty());
    let inhibited = service.inhibited();
    assert!(!inhibited.get());
    service.inhibitors.set(vec![Inhibitor {
        cookie: 1,
        app: "mpv".into(),
        reason: "video".into(),
        peer: ":1.5".into(),
    }]);
    assert!(inhibited.get());
}

/// A client's call on the freedesktop interface.
fn call<B>(
    connection: &zbus::blocking::Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection.call_method(Some(interface), path, Some(interface), method, body)
}

/// Runs `f` on a thread (the zbus blocking client must not block the loop's thread) and waits on the loop for it.
async fn on_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let handle = std::thread::spawn(f);
    while !handle.is_finished() {
        hypertk::core::sleep(Duration::from_millis(5)).await;
    }
    handle.join().unwrap()
}

#[test]
fn inhibit_uninhibit_active_and_requests() {
    let Some(bus) = private_bus("idless") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let client = bus.blocking_connection().unwrap();
    let client_name = client.unique_name().unwrap().to_string();
    run(&event_loop, async {
        let session = bus.connect().await.unwrap();
        let service = ScreenSaverService::serve(session);
        until(|| service.claimed.get().len() == 2).await;
        assert_eq!(service.claimed.get(), [FREEDESKTOP_NAME, GNOME_NAME]);

        let requests = Rc::new(RefCell::new(Vec::new()));
        let _requests = {
            let requests = requests.clone();
            service
                .requests
                .connect(move |request| requests.borrow_mut().push(*request))
        };

        // Cookies count from 1, on every path and name; the app is shortened.
        let first = client.clone();
        let (one, two, three) = on_thread(move || {
            let cookie = |path: &str, interface: &str, app: &str| -> u32 {
                call(&first, path, interface, "Inhibit", &(app, "video playing"))
                    .unwrap()
                    .body()
                    .deserialize()
                    .unwrap()
            };
            (
                cookie(
                    "/org/freedesktop/ScreenSaver",
                    FREEDESKTOP_NAME,
                    "/usr/bin/firefox",
                ),
                cookie("/ScreenSaver", FREEDESKTOP_NAME, "org.mozilla.firefox"),
                cookie(GNOME_PATH, GNOME_NAME, "mpv"),
            )
        })
        .await;
        assert_eq!((one, two, three), (1, 2, 3));
        let list = service.inhibitors.get();
        assert_eq!(
            list.iter()
                .map(|inhibitor| inhibitor.app.as_str())
                .collect::<Vec<_>>(),
            ["firefox", "org.mozilla.firefox", "mpv"]
        );
        assert!(list.iter().all(|inhibitor| inhibitor.peer == client_name));
        assert!(service.inhibited().get());

        // Empty arguments are InvalidArgs; an audio-only reason gives 0 and no inhibitor.
        let second = client.clone();
        let (empty_app, empty_reason, audio) = on_thread(move || {
            let error_name = |result: zbus::Result<zbus::Message>| match result {
                Err(zbus::Error::MethodError(name, _, _)) => name.to_string(),
                other => format!("{other:?}"),
            };
            let path = "/org/freedesktop/ScreenSaver";
            (
                error_name(call(
                    &second,
                    path,
                    FREEDESKTOP_NAME,
                    "Inhibit",
                    &("", "video"),
                )),
                error_name(call(
                    &second,
                    path,
                    FREEDESKTOP_NAME,
                    "Inhibit",
                    &("app", ""),
                )),
                call(
                    &second,
                    path,
                    FREEDESKTOP_NAME,
                    "Inhibit",
                    &("music", "Playing audio"),
                )
                .unwrap()
                .body()
                .deserialize::<u32>()
                .unwrap(),
            )
        })
        .await;
        assert_eq!(empty_app, "org.freedesktop.DBus.Error.InvalidArgs");
        assert_eq!(empty_reason, "org.freedesktop.DBus.Error.InvalidArgs");
        assert_eq!(audio, 0);
        assert_eq!(service.inhibitors.get().len(), 3);

        // UnInhibit removes one; unknown cookies are ignored.
        let third = client.clone();
        on_thread(move || {
            let path = "/org/freedesktop/ScreenSaver";
            call(&third, path, FREEDESKTOP_NAME, "UnInhibit", &(2u32,)).unwrap();
            call(&third, path, FREEDESKTOP_NAME, "UnInhibit", &(99u32,)).unwrap();
        })
        .await;
        until(|| service.inhibitors.get().len() == 2).await;
        assert_eq!(
            service
                .inhibitors
                .get()
                .iter()
                .map(|inhibitor| inhibitor.cookie)
                .collect::<Vec<_>>(),
            [1, 3]
        );

        // GetActive follows `active`; ActiveChanged is emitted on both names.
        let signals = Arc::new(std::sync::Mutex::new(Vec::new()));
        let listener = bus.blocking_connection().unwrap();
        let watch = {
            let listener = listener.clone();
            let signals = signals.clone();
            std::thread::spawn(move || {
                let proxy = zbus::blocking::Proxy::new(
                    &listener,
                    FREEDESKTOP_NAME,
                    "/org/freedesktop/ScreenSaver",
                    FREEDESKTOP_NAME,
                )
                .unwrap();
                let mut stream = proxy.receive_signal("ActiveChanged").unwrap();
                if let Some(message) = stream.next() {
                    signals
                        .lock()
                        .unwrap()
                        .push(message.body().deserialize::<bool>().unwrap());
                }
            })
        };
        // The listener's match rule is in place before the change (a short wait for the thread to add it).
        hypertk::core::sleep(Duration::from_millis(300)).await;
        service.active.set(true);
        let fourth = client.clone();
        let active: bool = on_thread(move || {
            call(&fourth, GNOME_PATH, GNOME_NAME, "GetActive", &())
                .unwrap()
                .body()
                .deserialize()
                .unwrap()
        })
        .await;
        assert!(active);
        until(|| watch.is_finished()).await;
        assert_eq!(*signals.lock().unwrap(), [true]);

        // SetActive and Lock reach `requests`.
        let fifth = client.clone();
        on_thread(move || {
            let path = "/org/freedesktop/ScreenSaver";
            call(&fifth, path, FREEDESKTOP_NAME, "SetActive", &(true,)).unwrap();
            call(&fifth, path, FREEDESKTOP_NAME, "SetActive", &(false,)).unwrap();
            call(&fifth, GNOME_PATH, GNOME_NAME, "Lock", &()).unwrap();
        })
        .await;
        until(|| requests.borrow().len() == 3).await;
        assert_eq!(
            *requests.borrow(),
            [
                ScreenSaverRequest::SetActive(true),
                ScreenSaverRequest::SetActive(false),
                ScreenSaverRequest::Lock
            ]
        );
    });
}

#[test]
fn a_peer_that_leaves_loses_its_inhibitors() {
    let Some(bus) = private_bus("idlesspr") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    run(&event_loop, async {
        let session = bus.connect().await.unwrap();
        let service = ScreenSaverService::serve(session);
        until(|| service.claimed.get().len() == 2).await;
        let address = bus.address().to_owned();
        let stays = bus.blocking_connection().unwrap();
        // The connection that stays is handed back and kept until the end.
        let _stays = on_thread(move || {
            let leaving = zbus::blocking::connection::Builder::address(address.as_str())
                .unwrap()
                .build()
                .unwrap();
            call(
                &leaving,
                "/ScreenSaver",
                FREEDESKTOP_NAME,
                "Inhibit",
                &("player", "video"),
            )
            .unwrap();
            call(
                &stays,
                "/ScreenSaver",
                FREEDESKTOP_NAME,
                "Inhibit",
                &("browser", "video"),
            )
            .unwrap();
            drop(leaving);
            stays
        })
        .await;
        until(|| service.inhibitors.get().len() == 1).await;
        assert_eq!(service.inhibitors.get()[0].app, "browser");
    });
}

#[test]
fn a_name_owned_by_another_program_is_not_served() {
    let Some(bus) = private_bus("idlessow") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    // An idle daemon owns the freedesktop name first.
    let daemon = bus.blocking_connection().unwrap();
    daemon.request_name(FREEDESKTOP_NAME).unwrap();
    run(&event_loop, async {
        let session = bus.connect().await.unwrap();
        let service = ScreenSaverService::serve(session);
        until(|| service.bus().is_some()).await;
        assert_eq!(service.claimed.get(), [GNOME_NAME]);
    });
    drop(daemon);
}
