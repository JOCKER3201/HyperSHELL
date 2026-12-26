// hyper-shell, no QML counterpart: tests of the notification and its action listener against a fake
// org.freedesktop.Notifications on a private dbus-daemon (the Desktop Notifications Specification 1.2's Notify,
// ActionInvoked and NotificationClosed).
//
// Owner: app-screenshot.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hypertk::core::EventLoop;
use hypertk::core::xdg::XdgDirs;
use hypertk_dbus::testing::PrivateBus;
use hypertk_dbus::zbus;
use hypertk_dbus::zvariant::OwnedValue;

use super::*;

/// The arguments of one `Notify` call.
type NotifyArgs = (
    String,
    u32,
    String,
    String,
    String,
    Vec<String>,
    HashMap<String, OwnedValue>,
    i32,
);

/// A fake notification server: answers `Notify` with ids from 42 on and records the arguments.
struct FakeServer {
    connection: zbus::blocking::Connection,
    calls: Arc<Mutex<Vec<NotifyArgs>>>,
}

impl FakeServer {
    fn start(bus: &PrivateBus) -> FakeServer {
        let connection = bus.blocking_connection().expect("a connection");
        // The message stream exists before the name is owned: a call that arrives right after `request_name` is
        // queued on it (a stream created later by the thread would miss it, and the caller would wait out zbus's
        // 25 s method timeout).
        let messages = zbus::blocking::MessageIterator::from(&connection);
        connection.request_name(NOTIFY_DEST).expect("the name");
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (thread_connection, thread_calls) = (connection.clone(), calls.clone());
        std::thread::spawn(move || {
            let mut next_id = 42u32;
            for message in messages {
                let Ok(message) = message else { return };
                let header = message.header();
                if message.message_type() != zbus::message::Type::MethodCall
                    || header.member().map(|m| m.as_str()) != Some("Notify")
                {
                    continue;
                }
                if let Ok(args) = message.body().deserialize::<NotifyArgs>() {
                    thread_calls.lock().unwrap().push(args);
                }
                if thread_connection.reply(&header, &next_id).is_err() {
                    return;
                }
                next_id += 1;
            }
        });
        FakeServer { connection, calls }
    }

    fn emit(&self, member: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) {
        self.connection
            .emit_signal(None::<()>, NOTIFY_PATH, NOTIFY_INTERFACE, member, body)
            .expect("a signal");
    }
}

/// Runs `emit` every 100 ms until the listener task finishes (its match rule may take a moment under load); its
/// result.
fn signal_until_done(
    event_loop: &EventLoop,
    waiting: hypertk::core::Task<WaitResult>,
    emit: impl Fn(),
) -> WaitResult {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !waiting.is_finished() {
        assert!(Instant::now() < deadline, "the listener saw no signal");
        emit();
        event_loop
            .block_on(hypertk::core::sleep(Duration::from_millis(100)))
            .unwrap();
    }
    event_loop.block_on(waiting).unwrap()
}

fn event_loop() -> EventLoop {
    EventLoop::current().unwrap_or_else(|| EventLoop::new().expect("an event loop"))
}

#[test]
fn notify_arguments() {
    let Some(private) = PrivateBus::start("shotnot") else {
        return;
    };
    let server = FakeServer::start(&private);
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .unwrap()
        .expect("a bus");

    // File and clipboard, with a thumbnail: image-data, the default action.
    let id = event_loop
        .block_on(send_on(
            &bus,
            &NotifyResult {
                file_path: "/pictures/Screenshots/screenshot_2026-01-02_03-04-05.png".into(),
                clipboard: true,
                image_data: vec![1, 2, 3, 255, 4, 5, 6, 255],
                width: 2,
                height: 1,
            },
        ))
        .unwrap();
    assert_eq!(id, 42);
    // Clipboard only: no action, so the id is not returned.
    let id = event_loop
        .block_on(send_on(
            &bus,
            &NotifyResult {
                clipboard: true,
                image_data: vec![9, 9, 9, 255],
                width: 1,
                height: 1,
                ..NotifyResult::default()
            },
        ))
        .unwrap();
    assert_eq!(id, 0);
    // File only, without pixels: image-path.
    let id = event_loop
        .block_on(send_on(
            &bus,
            &NotifyResult {
                file_path: "/x/shot.jpg".into(),
                ..NotifyResult::default()
            },
        ))
        .unwrap();
    assert_eq!(id, 44);

    let calls = server.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    let (app, replaces, icon, summary, body, actions, hints, timeout) = &calls[0];
    assert_eq!(
        (app.as_str(), *replaces, icon.as_str()),
        ("Screenshot", 0, "")
    );
    assert_eq!(summary, "Screenshot captured");
    assert_eq!(
        body,
        "screenshot_2026-01-02_03-04-05.png\nCopied to clipboard"
    );
    assert_eq!(actions, &["default", "Open"]);
    assert_eq!(*timeout, 5000);
    assert_eq!(hints.len(), 1);
    let image = hints.get("image-data").expect("image-data");
    assert_eq!(image.value_signature().to_string(), "(iiibiiay)");
    let image: (i32, i32, i32, bool, i32, i32, Vec<u8>) = image
        .try_clone()
        .unwrap()
        .try_into()
        .expect("the structure");
    assert_eq!(
        image,
        (2, 1, 8, true, 8, 4, vec![1, 2, 3, 255, 4, 5, 6, 255])
    );

    let (_, _, _, _, body, actions, hints, _) = &calls[1];
    assert_eq!(body, "Copied to clipboard");
    assert!(actions.is_empty());
    assert!(hints.contains_key("image-data"));

    let (_, _, _, _, body, actions, hints, _) = &calls[2];
    assert_eq!(body, "shot.jpg");
    assert_eq!(actions, &["default", "Open"]);
    let path: String = hints
        .get("image-path")
        .expect("image-path")
        .try_clone()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(path, "/x/shot.jpg");
}

#[test]
fn no_server_is_id_zero() {
    let Some(private) = PrivateBus::start("shotnone") else {
        return;
    };
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .unwrap()
        .expect("a bus");
    let id = event_loop
        .block_on(send_on(
            &bus,
            &NotifyResult {
                file_path: "/x.png".into(),
                ..NotifyResult::default()
            },
        ))
        .unwrap();
    assert_eq!(id, 0);
}

/// A fixture XDG tree under `CARGO_TARGET_TMPDIR`: a desktop entry whose Exec records the file it opens as a symbolic
/// link, and a mimeapps.list making it the default for `image/png` and `inode/directory`.
fn fixture(name: &str) -> (PathBuf, XdgDirs) {
    let root = crate::test_support::tmp_dir()
        .join("hyper-screenshot-notify")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let config = root.join("config");
    let applications = root.join("data/applications");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&applications).unwrap();
    let opened = root.join("opened");
    std::fs::write(
        applications.join("test-opener.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Test opener\nExec=ln -s %f {}\nMimeType=image/png;inode/directory;\n",
            opened.display()
        ),
    )
    .unwrap();
    std::fs::write(
        config.join("mimeapps.list"),
        "[Default Applications]\nimage/png=test-opener.desktop\ninode/directory=test-opener.desktop\n",
    )
    .unwrap();
    let xdg = XdgDirs {
        home: Some(root.clone()),
        config_home: Some(config),
        data_home: Some(root.join("data")),
        state_home: None,
        cache_home: None,
        runtime_dir: None,
        config_dirs: Vec::new(),
        data_dirs: Vec::new(),
    };
    (root, xdg)
}

/// Waits (running the loop, which reaps the launched child) until `path` exists.
fn wait_for_link(event_loop: &EventLoop, path: &Path) -> Option<PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let path = path.to_owned();
    event_loop
        .block_on(async move {
            loop {
                if let Ok(target) = std::fs::read_link(&path) {
                    return Some(target);
                }
                if Instant::now() >= deadline {
                    return None;
                }
                hypertk::core::sleep(Duration::from_millis(20)).await;
            }
        })
        .unwrap()
}

#[test]
fn the_listener_opens_the_file_on_the_default_action() {
    let Some(private) = PrivateBus::start("shotlis") else {
        return;
    };
    let server = FakeServer::start(&private);
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .unwrap()
        .expect("a bus");
    let waiting = {
        let bus = bus.clone();
        event_loop.spawn_local(async move { wait_on(&bus, 7, Duration::from_secs(20)).await })
    };
    // Other notifications' signals are ignored; the signals repeat until the listener's match rule is in place.
    let result = signal_until_done(&event_loop, waiting, || {
        server.emit("ActionInvoked", &(8u32, "default"));
        server.emit("NotificationClosed", &(9u32, 2u32));
        server.emit("ActionInvoked", &(7u32, "default"));
    });
    assert_eq!(
        result,
        WaitResult {
            action: "default".into(),
            invoked: true,
            timed_out: false
        }
    );

    let (root, xdg) = fixture("default");
    let file = root.join("shot.png");
    std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
    assert_eq!(
        default_application("image/png", &xdg).map(|entry| entry.id),
        Some("test-opener.desktop".to_owned())
    );
    handle_action(&result.action, file.to_str().unwrap(), &xdg);
    assert_eq!(wait_for_link(&event_loop, &root.join("opened")), Some(file));
}

/// `ActionInvoked` counts only from the owner of org.freedesktop.Notifications: another client emitting it with the
/// interface and path (here reaching the listener's connection through a wider match rule another part of the program
/// has) does not open anything.
#[test]
fn only_the_servers_signals_count() {
    let Some(private) = PrivateBus::start("shotown") else {
        return;
    };
    let server = FakeServer::start(&private);
    let impostor = private.blocking_connection().expect("a connection");
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .unwrap()
        .expect("a bus");
    let seen = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let _wide = {
        let seen = seen.clone();
        let rule = signal_rule(None, Some(NOTIFY_PATH), NOTIFY_INTERFACE, None).unwrap();
        event_loop
            .block_on(SignalWatch::new(&bus, rule, move |_| {
                seen.set(seen.get() + 1)
            }))
            .unwrap()
            .expect("the wide watch")
    };
    let waiting = {
        let bus = bus.clone();
        event_loop.spawn_local(async move { wait_on(&bus, 7, Duration::from_secs(20)).await })
    };
    let result = signal_until_done(&event_loop, waiting, || {
        impostor
            .emit_signal(
                None::<()>,
                NOTIFY_PATH,
                NOTIFY_INTERFACE,
                "ActionInvoked",
                &(7u32, "default"),
            )
            .expect("the impostor's signal");
        // Once the impostor's signals reach the connection, the server closes the notification.
        if seen.get() >= 3 {
            server.emit("NotificationClosed", &(7u32, 2u32));
        }
    });
    assert_eq!(
        result,
        WaitResult::default(),
        "closed by the server, never invoked by the impostor"
    );
}

#[test]
fn the_folder_action_opens_the_directory() {
    let event_loop = event_loop();
    let (root, xdg) = fixture("folder");
    let file = root.join("shots/shot.png");
    handle_action("folder", file.to_str().unwrap(), &xdg);
    assert_eq!(
        wait_for_link(&event_loop, &root.join("opened")),
        Some(root.join("shots"))
    );
    // No default application: nothing happens.
    let (root, mut xdg) = fixture("none");
    xdg.config_home = Some(root.join("nowhere"));
    xdg.data_home = Some(root.join("nowhere"));
    assert!(default_application("image/png", &xdg).is_none());
    handle_action("default", root.join("x.png").to_str().unwrap(), &xdg);
    handle_action("dismiss", root.join("x.png").to_str().unwrap(), &xdg);
    assert!(std::fs::symlink_metadata(root.join("opened")).is_err());
}

#[test]
fn closing_ends_the_listener_and_the_wait_times_out() {
    let Some(private) = PrivateBus::start("shotclo") else {
        return;
    };
    let server = FakeServer::start(&private);
    let event_loop = event_loop();
    let bus = event_loop
        .block_on(private.connect())
        .unwrap()
        .expect("a bus");
    let waiting = {
        let bus = bus.clone();
        event_loop.spawn_local(async move { wait_on(&bus, 3, Duration::from_secs(20)).await })
    };
    let result = signal_until_done(&event_loop, waiting, || {
        server.emit("NotificationClosed", &(3u32, 1u32));
    });
    assert_eq!(result, WaitResult::default());
    let timed_out = event_loop
        .block_on(wait_on(&bus, 5, Duration::from_millis(200)))
        .unwrap();
    assert!(timed_out.timed_out && !timed_out.invoked);
}

#[test]
fn bodies_and_types() {
    assert_eq!(mime_of("/a/b.PNG"), "image/png");
    assert_eq!(mime_of("/a/b.jpeg"), "image/jpeg");
    assert_eq!(mime_of("/a/b.ppm"), "image/x-portable-pixmap");
    assert_eq!(
        body_of(&NotifyResult {
            file_path: "/a/b.png".into(),
            ..NotifyResult::default()
        }),
        "b.png"
    );
    assert_eq!(body_of(&NotifyResult::default()), "");
}
