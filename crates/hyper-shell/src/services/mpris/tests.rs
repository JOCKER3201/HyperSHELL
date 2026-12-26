// hyper-shell, no QML counterpart: the tests of the Mpris adapter: headless requests, and a fake player on a private
// session bus written from the MPRIS D-Bus Interface Specification 2.2 (`org.mpris.MediaPlayer2` and its `.Player`
// interface: `PlaybackStatus`, `Metadata` with `xesam:title`, `xesam:artist`, `mpris:length` in µs, `mpris:artUrl`,
// `Position`, the `Can*` flags, `PlayPause`, `Play`, `Pause`, `Next`, `Previous`, `SetPosition(o, x)`, `Raise`).

use std::collections::HashMap;

use hypertk_dbus::zvariant::{ObjectPath, OwnedValue, Value};

use super::*;
use crate::services::fakes::{CallLog, fake_service, private_bus, run, until};

#[test]
fn a_headless_adapter_records_its_requests() {
    let mpris = Mpris::headless();
    mpris.toggle_playing("org.mpris.MediaPlayer2.a");
    mpris.next("org.mpris.MediaPlayer2.a");
    mpris.previous("org.mpris.MediaPlayer2.a");
    mpris.raise("org.mpris.MediaPlayer2.a");
    mpris.set_position("org.mpris.MediaPlayer2.a", 12.5);
    mpris.update_position("org.mpris.MediaPlayer2.a");
    assert_eq!(
        mpris.recorded(),
        [
            "toggle org.mpris.MediaPlayer2.a",
            "next org.mpris.MediaPlayer2.a",
            "previous org.mpris.MediaPlayer2.a",
            "raise org.mpris.MediaPlayer2.a",
            "position org.mpris.MediaPlayer2.a 12.5"
        ]
    );
}

struct FakeRoot {
    log: CallLog,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl FakeRoot {
    fn raise(&self) {
        self.log.push("Raise");
    }

    #[zbus(property)]
    fn identity(&self) -> String {
        "Test Player".to_owned()
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "org.example.Player".to_owned()
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
}

struct FakePlayer {
    log: CallLog,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl FakePlayer {
    fn play_pause(&self) {
        self.log.push("PlayPause");
    }

    fn play(&self) {
        self.log.push("Play");
    }

    fn pause(&self) {
        self.log.push("Pause");
    }

    fn next(&self) {
        self.log.push("Next");
    }

    fn previous(&self) {
        self.log.push("Previous");
    }

    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        self.log.push(format!("SetPosition({track}, {position})"));
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        "Playing".to_owned()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        HashMap::from([
            (
                "mpris:trackid".to_owned(),
                OwnedValue::try_from(Value::from(
                    ObjectPath::try_from("/org/example/track/1").unwrap(),
                ))
                .unwrap(),
            ),
            (
                "xesam:title".to_owned(),
                OwnedValue::from(zbus::zvariant::Str::from("Song")),
            ),
            (
                "xesam:artist".to_owned(),
                OwnedValue::try_from(Value::from(vec!["A".to_owned(), "B".to_owned()])).unwrap(),
            ),
            ("mpris:length".to_owned(), OwnedValue::from(180_000_000i64)),
            (
                "mpris:artUrl".to_owned(),
                OwnedValue::from(zbus::zvariant::Str::from("file:///covers/a.png")),
            ),
        ])
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        10_000_000
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        false
    }
}

#[test]
fn a_player_is_listed_with_its_track_and_its_methods_reach_it() {
    let Some(session) = private_bus("mpris") else {
        println!("skipped: dbus-daemon not found");
        return;
    };
    let event_loop = crate::core::nm_connections::test_support::event_loop();
    let log = CallLog::default();
    let _player = fake_service(
        &session,
        Some("org.mpris.MediaPlayer2.test"),
        |connection| {
            let server = connection.object_server();
            server
                .at("/org/mpris/MediaPlayer2", FakeRoot { log: log.clone() })
                .unwrap();
            server
                .at("/org/mpris/MediaPlayer2", FakePlayer { log: log.clone() })
                .unwrap();
        },
    );
    let mpris = Mpris::headless();
    let player = run(&event_loop, async {
        let bus = session.connect().await.unwrap();
        let service = hypertk_svc_system::Mpris::new(&bus).unwrap();
        Mpris::bind(&mpris, service);
        until(|| !mpris.players.get().is_empty()).await;
        let player = mpris.players.get()[0].clone();
        mpris.toggle_playing(&player.id);
        mpris.next(&player.id);
        mpris.raise(&player.id);
        mpris.set_position(&player.id, 42.0);
        until(|| log.all().len() >= 4).await;
        player
    });
    assert_eq!(player.id, "org.mpris.MediaPlayer2.test");
    assert_eq!(player.identity, "Test Player");
    assert_eq!(player.desktop_entry, "org.example.Player");
    assert!(player.is_playing());
    assert_eq!(player.track_title, "Song");
    assert_eq!(player.track_artist, "A, B");
    assert_eq!(player.track_art_url, "file:///covers/a.png");
    assert_eq!(player.length, 180.0);
    assert!(player.length_supported);
    assert!(
        player.position >= 10.0 && player.position < 15.0,
        "{}",
        player.position
    );
    assert!(player.can_control && player.can_play && player.can_pause && player.can_seek);
    assert!(player.can_go_next && !player.can_go_previous && player.can_raise);
    assert!(player.can_toggle_playing);
    // Playing: togglePlaying pauses (hypertk-svc-system's `toggle_playing`).
    let calls = log.all();
    assert!(
        calls.contains(&"Pause".to_owned()) || calls.contains(&"PlayPause".to_owned()),
        "{calls:?}"
    );
    assert!(calls.contains(&"Next".to_owned()));
    assert!(calls.contains(&"Raise".to_owned()));
    assert!(
        calls.contains(&"SetPosition(/org/example/track/1, 42000000)".to_owned()),
        "{calls:?}"
    );
    // positionChanged(): the snapshot moves on with the clock while playing.
    std::thread::sleep(std::time::Duration::from_millis(300));
    mpris.update_position(&player.id);
    assert!(mpris.players.get()[0].position >= player.position + 0.2);
}
