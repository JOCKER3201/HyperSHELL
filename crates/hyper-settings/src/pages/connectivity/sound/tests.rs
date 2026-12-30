// hyper-shell, no QML counterpart: tests of the Sound page's model and state: the view of an audio graph (from nodes
// written by hand), the balance arithmetic, the sound themes of a fixture root, and the state against a private
// PipeWire daemon whose nodes, volumes and metadata the system's own tools (`pw-dump`, `pw-metadata`) read as the
// independent party. Expected values come from PipeWire's Props (linear `channelVolumes`, the cubic scale of
// hypertk-pipewire's contract), never from the code under test.
//
// Owner: settings-connectivity.

use std::time::Duration;

use hypertk_pipewire::{NodeState, NodeVolume, Properties, VolumeControl};

use super::*;
use crate::data::KeyRef;
use crate::pages::connectivity::fake_pipewire as pipewire;
use crate::pages::connectivity::test_support::{FakeUi, event_loop, run_until, services};
use hypertk::dconf::Variant;

fn node(id: u32, name: &str, kind: NodeKind, volumes: Option<(&[f32], bool)>) -> AudioNode {
    AudioNode {
        id,
        serial: None,
        name: name.to_owned(),
        description: String::new(),
        nickname: String::new(),
        media_class: String::new(),
        kind,
        application_name: String::new(),
        icon_name: String::new(),
        properties: Properties::new(),
        device_id: None,
        route_device: None,
        state: NodeState::Running,
        ready: true,
        volume: volumes.map(|(channel_volumes, muted)| NodeVolume {
            channel_volumes: channel_volumes.to_vec(),
            channels: hypertk_pipewire::volume::default_channel_map(channel_volumes.len()),
            muted,
            volume_step: None,
            control: VolumeControl::Node,
        }),
    }
}

#[test]
fn the_balance_of_two_channels_runs_from_left_to_right() {
    assert_eq!(balance_of(1.0, 1.0), 0.0);
    assert_eq!(balance_of(0.0, 0.0), 0.0);
    assert!(
        (balance_of(0.5, 1.0) - 0.5).abs() < 1e-9,
        "right louder is positive"
    );
    assert!(
        (balance_of(1.0, 0.5) + 0.5).abs() < 1e-9,
        "left louder is negative"
    );
    assert_eq!(balance_of(0.0, 1.0), 1.0);
    assert_eq!(balance_of(1.0, 0.0), -1.0);
}

#[test]
fn a_balance_keeps_the_mean_and_reads_back_as_set() {
    for mean in [0.2f32, 0.5, 0.8, 1.0] {
        for step in -10..=10 {
            let balance = f64::from(step) / 10.0;
            let [left, right] = channels_for(mean, balance);
            assert!(
                ((left + right) / 2.0 - mean).abs() < 1e-5,
                "mean {mean} balance {balance}: {left} {right}"
            );
            assert!(
                (balance_of(left, right) - balance).abs() < 1e-5,
                "mean {mean} balance {balance}: {left} {right}"
            );
        }
    }
    let [left, right] = channels_for(0.5, 0.5);
    assert!((left - 1.0 / 3.0).abs() < 1e-6 && (right - 2.0 / 3.0).abs() < 1e-6);
}

#[test]
fn a_balance_never_makes_a_channel_louder_than_it_or_full_volume_was() {
    // At full volume the mean-keeping split would give the louder channel 2.0 on the cubic scale (eight times the
    // amplitude): it stays at 1.0 and the other follows the balance.
    let [left, right] = rebalanced(1.0, 1.0, 1.0);
    assert!(
        (right - 1.0).abs() < 1e-6 && left.abs() < 1e-6,
        "{left} {right}"
    );
    let [left, right] = rebalanced(1.0, 1.0, -0.5);
    assert!(
        (left - 1.0).abs() < 1e-6 && (right - 0.5).abs() < 1e-6,
        "{left} {right}"
    );
    assert!((balance_of(left, right) + 0.5).abs() < 1e-6);
    // Below the cap the mean is kept, as before.
    let [left, right] = rebalanced(0.5, 0.5, 0.5);
    assert!((left - 1.0 / 3.0).abs() < 1e-6 && (right - 2.0 / 3.0).abs() < 1e-6);
    // A pair already louder than 100 % (set by another tool) may stay as loud as it was, not louder.
    let [left, right] = rebalanced(1.5, 1.5, 1.0);
    assert!(
        (right - 1.5).abs() < 1e-6 && left.abs() < 1e-6,
        "{left} {right}"
    );
}

#[test]
fn a_nodes_label_is_its_description_then_its_nickname_then_its_name() {
    let mut sink = node(1, "alsa_output.x", NodeKind::AudioSink, None);
    assert_eq!(label_of(&sink), "alsa_output.x");
    sink.nickname = "Speakers".to_owned();
    assert_eq!(label_of(&sink), "Speakers");
    sink.description = "Built-in Audio".to_owned();
    assert_eq!(label_of(&sink), "Built-in Audio");
    // A description that only repeats the name says nothing.
    sink.description = sink.name.clone();
    assert_eq!(label_of(&sink), "Speakers");
}

#[test]
fn the_view_lists_devices_without_monitors_and_picks_the_defaults() {
    let mut speakers = node(
        10,
        "out.speakers",
        NodeKind::AudioSink,
        Some((&[0.5, 0.5], false)),
    );
    speakers.description = "Speakers".to_owned();
    let headset = node(
        11,
        "out.headset",
        NodeKind::AudioSink,
        Some((&[1.0, 0.5], true)),
    );
    let monitor = node(12, "out.speakers.monitor", NodeKind::AudioSink, None);
    let mut microphone = node(20, "in.mic", NodeKind::AudioSource, Some((&[0.75], false)));
    microphone.description = "Microphone".to_owned();
    let nodes = [speakers, headset, monitor, microphone];
    let defaults = DefaultNodes {
        audio_sink: None,
        audio_source: Some("in.mic".to_owned()),
        configured_audio_sink: Some("out.headset".to_owned()),
        configured_audio_source: None,
    };
    let view = sound_view(&nodes, &defaults);
    let sinks: Vec<_> = view
        .sinks
        .iter()
        .map(|device| device.name.as_str())
        .collect();
    assert_eq!(
        sinks,
        ["out.speakers", "out.headset"],
        "the monitor is left out"
    );
    assert_eq!(view.sources.len(), 1);
    assert_eq!(
        view.default_sink,
        Some(11),
        "the configured default counts when no default is set"
    );
    assert_eq!(view.default_source, Some(20));
    let headset = view.sink().expect("the default sink");
    assert!(headset.muted && headset.stereo);
    assert!(
        (headset.balance + 0.5).abs() < 1e-6,
        "the left channel is louder"
    );
    assert!(
        (headset.volume - 0.75).abs() < 1e-6,
        "the mean of the channels"
    );
    let mic = view.source().expect("the default source");
    assert!(!mic.stereo && mic.has_volume);
    assert_eq!(mic.icon, "mic");
    assert_eq!(view.sinks[0].label, "Speakers");
    assert_eq!(view.sinks[0].icon, "speaker");
}

#[test]
fn a_node_without_a_volume_cannot_be_written() {
    let nodes = [node(1, "out.x", NodeKind::AudioSink, None)];
    let view = sound_view(&nodes, &DefaultNodes::default());
    assert!(!view.sinks[0].has_volume);
    assert_eq!(view.default_sink, None);
}

#[test]
fn playback_streams_become_rows_with_their_volume_and_mute() {
    let mut stream = node(
        30,
        "stream.1",
        NodeKind::AudioOutputStream,
        Some((&[0.5], true)),
    );
    stream.application_name = "Player".to_owned();
    stream.properties.insert("media.name", "Song");
    let recording = node(
        31,
        "stream.2",
        NodeKind::AudioInputStream,
        Some((&[1.0], false)),
    );
    let view = sound_view(&[stream, recording], &DefaultNodes::default());
    assert_eq!(
        view.streams.len(),
        1,
        "recording streams are not volume levels"
    );
    let rows = stream_rows(&view, 1.0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "30");
    assert_eq!(
        (rows[0].title.as_str(), rows[0].hint.as_str()),
        ("Player", "Song")
    );
    assert_eq!(
        rows[0].trailing[0],
        Trail::Slider {
            id: "volume",
            percent: 50.0,
            max: 100.0,
            enabled: false
        },
        "a muted stream's slider is off"
    );
    assert!(matches!(
        rows[0].trailing[1],
        Trail::Icon {
            icon: "volume_off",
            ..
        }
    ));
    let empty = stream_rows(&SoundView::default(), 1.0);
    assert_eq!(empty.len(), 1);
    assert!(!empty[0].enabled && empty[0].title.contains("No application"));
}

#[test]
fn a_stream_whose_volume_is_unknown_has_its_controls_off() {
    let mut stream = node(40, "stream.9", NodeKind::AudioOutputStream, None);
    stream.application_name = "Silent".to_owned();
    let view = sound_view(&[stream], &DefaultNodes::default());
    assert!(!view.streams[0].has_volume);
    let rows = stream_rows(&view, 1.0);
    assert!(matches!(
        rows[0].trailing[0],
        Trail::Slider { enabled: false, .. }
    ));
    assert!(matches!(
        rows[0].trailing[1],
        Trail::Icon { enabled: false, .. }
    ));
}

#[test]
fn sound_themes_are_the_index_files_under_the_data_directories() {
    let event_loop = event_loop();
    let (services, dir) = services("sound-themes", &event_loop);
    let sounds = dir.join("root/usr/share/sounds");
    std::fs::create_dir_all(sounds.join("freedesktop")).unwrap();
    std::fs::create_dir_all(sounds.join("ocean")).unwrap();
    std::fs::create_dir_all(sounds.join("not-a-theme")).unwrap();
    std::fs::write(
        sounds.join("freedesktop/index.theme"),
        "[Sound Theme]\nDirectories=stereo\n",
    )
    .unwrap();
    std::fs::write(
        sounds.join("ocean/index.theme"),
        "[Other]\nName=Wrong\n[Sound Theme]\nName=Ocean Waves\n",
    )
    .unwrap();
    // The user's own directory wins for a name both have.
    let home_sounds = dir.join("home/.local/share/sounds/ocean");
    std::fs::create_dir_all(&home_sounds).unwrap();
    std::fs::write(
        home_sounds.join("index.theme"),
        "[Sound Theme]\nName=My Ocean\n",
    )
    .unwrap();
    let themes = sound_themes(&services);
    assert_eq!(
        themes,
        [
            ("freedesktop".to_owned(), "freedesktop".to_owned()),
            ("ocean".to_owned(), "My Ocean".to_owned())
        ]
    );
}

fn channel_volumes(props: &serde_json::Value) -> Vec<f64> {
    props
        .get("channelVolumes")
        .and_then(serde_json::Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(serde_json::Value::as_f64)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_state_follows_and_drives_a_private_pipewire_daemon() {
    let dir = crate::testing::tmp_dir("sound-daemon");
    let Some(daemon) = pipewire::Daemon::start(&dir.join("pw")) else {
        return;
    };
    let event_loop = event_loop();
    let ui = FakeUi::new();
    let state = SoundState::new(ui.clone());
    assert_eq!(
        state.availability.get(),
        Availability::Unavailable(NO_PIPEWIRE.to_owned()),
        "not connected yet"
    );
    state.connect(&ConnectOptions {
        remote: Some(daemon.socket().display().to_string()),
        ..ConnectOptions::default()
    });
    run_until(&event_loop, Duration::from_secs(20), "the devices", || {
        state.view.with(|view| {
            view.sinks
                .iter()
                .chain(view.sources.iter())
                .filter(|d| d.has_volume)
                .count()
                >= 2
        })
    });
    assert_eq!(state.availability.get(), Availability::Available);
    let view = state.view.get();
    let sink = view
        .sinks
        .iter()
        .find(|device| device.name == "test-sink")
        .expect("the sink")
        .clone();
    let source = view
        .sources
        .iter()
        .find(|device| device.name == "test-source")
        .expect("the source")
        .clone();
    assert_eq!(sink.label, "Test Sink");
    assert_eq!(
        u64::from(sink.id),
        daemon.node_id("test-sink").expect("pw-dump's id")
    );
    assert!(sink.stereo && (sink.volume - 1.0).abs() < 1e-6 && !sink.muted);
    assert_eq!(
        channel_volumes(&daemon.props("test-sink").unwrap()),
        [1.0, 1.0]
    );
    // No session manager: the daemon's default comes from the metadata the test writes.
    assert_eq!(view.default_sink, None);
    daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
    run_until(&event_loop, Duration::from_secs(10), "the default", || {
        state.default_sink() == Some(sink.id)
    });
    // Ours to PipeWire: 50 % on the cubic scale is 0.125 linear.
    state.set_volume(sink.id, 0.5);
    run_until(&event_loop, Duration::from_secs(10), "the volume", || {
        state
            .view
            .with(|view| view.sink().is_some_and(|d| (d.volume - 0.5).abs() < 1e-4))
    });
    let linear = channel_volumes(&daemon.props("test-sink").unwrap());
    assert!(
        linear.iter().all(|v| (v - 0.125).abs() < 1e-4),
        "{linear:?}"
    );
    // The balance moves the two channels apart and keeps their mean.
    state.set_balance(sink.id, 0.5);
    run_until(&event_loop, Duration::from_secs(10), "the balance", || {
        state
            .view
            .with(|view| view.sink().is_some_and(|d| (d.balance - 0.5).abs() < 1e-3))
    });
    let linear = channel_volumes(&daemon.props("test-sink").unwrap());
    let cubic: Vec<f64> = linear.iter().map(|v| v.cbrt()).collect();
    assert!(
        (cubic[0] - 1.0 / 3.0).abs() < 1e-3 && (cubic[1] - 2.0 / 3.0).abs() < 1e-3,
        "{cubic:?}"
    );
    assert!(
        state
            .view
            .with(|view| view.sink().is_some_and(|d| (d.volume - 0.5).abs() < 1e-3))
    );
    state.set_muted(sink.id, true);
    run_until(&event_loop, Duration::from_secs(10), "the mute", || {
        state.view.with(|view| view.sink().is_some_and(|d| d.muted))
    });
    assert_eq!(
        daemon.props("test-sink").unwrap().get("mute"),
        Some(&serde_json::json!(true))
    );
    // PipeWire to ours: another client unmutes it.
    let output = daemon.tool(
        "pw-cli",
        &[
            "set-param",
            &sink.id.to_string(),
            "Props",
            "{ mute: false }",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    run_until(&event_loop, Duration::from_secs(10), "the unmute", || {
        state
            .view
            .with(|view| view.sink().is_some_and(|d| !d.muted))
    });
    // The defaults are written as the configured defaults of the metadata.
    state.set_default_sink(&sink.name);
    state.set_default_source(&source.name);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the configured defaults",
        || {
            let metadata = daemon.metadata();
            metadata.contains("default.configured.audio.sink")
                && metadata.contains("default.configured.audio.source")
        },
    );
    let metadata = daemon.metadata();
    assert!(
        metadata.contains(r#"{"name":"test-sink"}"#)
            && metadata.contains(r#"{"name":"test-source"}"#),
        "{metadata}"
    );
    assert!(ui.toasts.borrow().is_empty(), "{:?}", ui.toasts.borrow());
    // The daemon goes away: the page says so.
    drop(daemon);
    run_until(
        &event_loop,
        Duration::from_secs(10),
        "the disconnect",
        || state.availability.get() == Availability::Unavailable(NO_PIPEWIRE.to_owned()),
    );
}

#[test]
fn without_a_daemon_the_page_says_pipewire_is_not_running() {
    let event_loop = event_loop();
    let dir = crate::testing::tmp_dir("sound-none");
    let state = SoundState::new(FakeUi::new());
    state.connect(&ConnectOptions {
        remote: Some(dir.join("no-socket").display().to_string()),
        ..ConnectOptions::default()
    });
    let _ = &event_loop;
    assert_eq!(
        state.availability.get(),
        Availability::Unavailable(NO_PIPEWIRE.to_owned())
    );
    // Writes without a service are ignored, not panics.
    state.set_volume(1, 0.5);
    state.set_muted(1, true);
    state.set_default_sink("x");
}

// ---- the page's rows -----------------------------------------------------------------------------------------------

use crate::frame::page_view::PageView;
use crate::pages::connectivity::test_support::{Driver, find, find_role, page_on};

#[test]
fn the_balance_is_told_in_words() {
    assert_eq!(balance_text(0.0), "Center");
    assert_eq!(
        balance_text(0.004),
        "Center",
        "under one per cent is the middle"
    );
    assert_eq!(balance_text(-1.0), "Left 100 %");
    assert_eq!(balance_text(-0.4), "Left 40 %");
    assert_eq!(balance_text(0.25), "Right 25 %");
    assert_eq!(balance_text(1.0), "Right 100 %");
}

/// The Sound page over a private daemon, in a window tall enough to show every row.
struct PageFx {
    event_loop: hypertk::core::EventLoop,
    driver: Driver,
    page: Rc<crate::page::PageContext>,
    view: Rc<PageView>,
    daemon: pipewire::Daemon,
}

impl PageFx {
    fn start(name: &str) -> Option<PageFx> {
        let dir = crate::testing::tmp_dir(name);
        let daemon = pipewire::Daemon::start(&dir.join("pw"))?;
        daemon.set_metadata("default.audio.sink", r#"{"name":"test-sink"}"#);
        daemon.set_metadata("default.audio.source", r#"{"name":"test-source"}"#);
        let (window, base) = crate::testing::context(1000.0, 2600.0);
        let page = page_on(None, Some(&daemon.socket()), &base, name);
        let view = PageView::new(&page, &crate::pages::connectivity::sound::page());
        let content = window.content_item();
        content.add_child(view.item());
        view.item().width.set(1000.0);
        view.item().height.set(2600.0);
        let fx = PageFx {
            event_loop: event_loop(),
            driver: Driver::new(window),
            page,
            view,
            daemon,
        };
        fx.wait("the volume rows", || {
            ["sound/output-volume", "sound/input-volume"]
                .iter()
                .all(|id| fx.view.row(id).is_some_and(|row| row.enabled()))
        });
        Some(fx)
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        run_until(&self.event_loop, Duration::from_secs(20), what, done);
        self.driver.frame();
    }

    fn part(&self, row: &str, part: &str) -> hypertk::Item {
        self.view
            .row(row)
            .and_then(|row| row.control().cloned())
            .and_then(|control| {
                control
                    .parts()
                    .into_iter()
                    .find(|(name, _)| *name == part)
                    .map(|(_, item)| item)
            })
            .unwrap_or_else(|| panic!("no part {part} in {row}"))
    }

    /// A click at the fraction `at` (0 to 1) of a slider's track.
    fn click_track(&self, row: &str, at: f32) {
        self.driver.frame();
        hypertk::settle();
        let track = self.part(row, "track").window_bounds();
        self.driver.click_at(hypertk::core::geom::Point::new(
            track.x + track.width * at,
            track.center().y,
        ));
    }
}

fn mute_of(daemon: &pipewire::Daemon, node: &str) -> Option<bool> {
    daemon
        .props(node)
        .and_then(|props| props.get("mute").and_then(serde_json::Value::as_bool))
}

#[test]
fn each_volume_is_one_row_a_slider_with_its_mute_button() {
    let Some(fx) = PageFx::start("sound-rows") else {
        return;
    };
    // No separate mute rows any more: the button is a part of the volume row.
    assert!(fx.view.row("sound/output-mute").is_none());
    assert!(fx.view.row("sound/input-mute").is_none());
    for row in ["sound/output-volume", "sound/input-volume"] {
        let report = fx.view.row(row).unwrap().report();
        assert!(report["parts"]["track"].is_object(), "{row}: {report}");
        assert!(report["parts"]["mute"].is_object(), "{row}: {report}");
        // The button sits before the slider, on the same line.
        let (mute, track) = (
            fx.part(row, "mute").window_bounds(),
            fx.part(row, "track").window_bounds(),
        );
        assert!(mute.right() <= track.x + 1.0, "{row}: {mute:?} {track:?}");
        assert!(
            (mute.center().y - track.center().y).abs() < 1.5,
            "{row}: {mute:?} {track:?}"
        );
    }
}

#[test]
fn the_output_rows_drive_the_sink_through_their_controls() {
    let Some(fx) = PageFx::start("sound-output") else {
        return;
    };
    // A click at the middle of the track: about half on the cubic scale (0.125 linear).
    fx.click_track("sound/output-volume", 0.5);
    fx.wait("the volume", || {
        let linear = channel_volumes(&fx.daemon.props("test-sink").unwrap());
        linear
            .first()
            .is_some_and(|v| (0.35..0.65).contains(&v.cbrt()))
    });
    // The mute button toggles the sink.
    assert_eq!(mute_of(&fx.daemon, "test-sink"), Some(false));
    fx.driver.click(&fx.part("sound/output-volume", "mute"));
    fx.wait("the mute", || {
        mute_of(&fx.daemon, "test-sink") == Some(true)
    });
    // The next click toggles what the page knows: wait until the page has heard of the change.
    let state = state_of::<SoundState>(&fx.page);
    fx.wait("the page following", || {
        state
            .view
            .with(|view| view.sink().is_some_and(|sink| sink.muted))
    });
    fx.driver.click(&fx.part("sound/output-volume", "mute"));
    fx.wait("the unmute", || {
        mute_of(&fx.daemon, "test-sink") == Some(false)
    });
    // The balance: the right end is all right, and the row says it in words.
    fx.click_track("sound/balance", 0.98);
    fx.wait("the balance", || {
        let linear = channel_volumes(&fx.daemon.props("test-sink").unwrap());
        linear.len() == 2 && linear[0] < 0.01 && linear[1] > 0.01
    });
    let control = fx
        .view
        .row("sound/balance")
        .unwrap()
        .control()
        .cloned()
        .unwrap();
    // Near the right end (the track's last pixels are the handle's): "Right" and a number of per cent.
    fx.wait("the words", || {
        control.value_text().get().starts_with("Right 9")
    });
    fx.click_track("sound/balance", 0.02);
    fx.wait("the left", || {
        control.value_text().get().starts_with("Left 9")
    });
    assert!(fx.page.overlay.snackbar_text().is_none());
}

#[test]
fn the_input_rows_drive_the_source_through_their_controls() {
    let Some(fx) = PageFx::start("sound-input") else {
        return;
    };
    fx.click_track("sound/input-volume", 0.5);
    fx.wait("the volume", || {
        let linear = channel_volumes(&fx.daemon.props("test-source").unwrap());
        linear
            .first()
            .is_some_and(|v| (0.35..0.65).contains(&v.cbrt()))
    });
    assert_eq!(mute_of(&fx.daemon, "test-source"), Some(false));
    fx.driver.click(&fx.part("sound/input-volume", "mute"));
    fx.wait("the mute", || {
        mute_of(&fx.daemon, "test-source") == Some(true)
    });
    // The microphone's own button: the icon follows the state.
    assert_eq!(
        mute_of(&fx.daemon, "test-sink"),
        Some(false),
        "the output is untouched"
    );
}

#[test]
fn the_device_dropdowns_set_the_configured_defaults() {
    let Some(fx) = PageFx::start("sound-dropdowns") else {
        return;
    };
    for (row, label, key) in [
        (
            "sound/output-device",
            "Test Sink",
            "default.configured.audio.sink",
        ),
        (
            "sound/input-device",
            "Test Source",
            "default.configured.audio.source",
        ),
    ] {
        let dropdown = fx.view.row(row).unwrap().control().cloned().unwrap();
        fx.driver.click(dropdown.item());
        fx.wait("the menu", || {
            fx.page
                .overlay
                .entries()
                .iter()
                .any(|(entry, _)| entry == label)
        });
        assert!(fx.page.overlay.activate(label));
        fx.wait("the default", || fx.daemon.metadata().contains(key));
    }
}

/// A playback stream the daemon keeps (`object.linger`) after `pw-cli` ends.
fn make_stream(daemon: &pipewire::Daemon) {
    let output = daemon.tool(
        "pw-cli",
        &[
            "create-node",
            "adapter",
            "{ factory.name=support.null-audio-sink node.name=player-stream media.class=Stream/Output/Audio \
             application.name=Player media.name=Song audio.position=[ FL FR ] object.linger=true }",
        ],
    );
    assert!(
        output.status.success(),
        "pw-cli: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_playback_streams_slider_and_mute_button_drive_its_node() {
    let Some(fx) = PageFx::start("sound-stream") else {
        return;
    };
    make_stream(&fx.daemon);
    fx.wait("the stream's row", || {
        find(fx.view.item(), "Player").is_some()
    });
    // The volume of a new stream arrives a moment after the stream itself: until then its controls are off.
    let state = state_of::<SoundState>(&fx.page);
    fx.wait("the stream's volume to be known", || {
        state
            .view
            .with(|view| view.streams.iter().any(|stream| stream.has_volume))
    });
    let row = find(fx.view.item(), "Player").unwrap();
    let slider = find_role(&row, hypertk::a11y::Role::Slider, None).expect("its slider");
    fx.driver.click(&slider);
    fx.wait("the stream's volume", || {
        let linear = channel_volumes(&fx.daemon.props("player-stream").unwrap());
        // Clicked in the middle of the slider's width less its label: well below full volume.
        linear.first().is_some_and(|v| *v < 0.9)
    });
    let mute = find(&row, "Mute").expect("its mute button");
    fx.driver.click(&mute);
    fx.wait("the stream's mute", || {
        mute_of(&fx.daemon, "player-stream") == Some(true)
    });
    fx.wait("the page following", || {
        state
            .view
            .with(|view| view.streams.iter().any(|stream| stream.muted))
    });
    fx.driver.click(&find(&row, "Mute").unwrap());
    fx.wait("the unmute", || {
        mute_of(&fx.daemon, "player-stream") == Some(false)
    });
}

// ---- fade, subwoofer, over-amplification and card profiles ----------------------------------------------------------

use hypertk_pipewire::AudioChannel as Ch;

/// 5.1 as PipeWire names it: front left and right, centre, low-frequency, rear left and right.
const SURROUND: [Ch; 6] = [
    Ch::FrontLeft,
    Ch::FrontRight,
    Ch::FrontCenter,
    Ch::LowFrequency,
    Ch::RearLeft,
    Ch::RearRight,
];

#[test]
fn the_fade_runs_from_the_rear_to_the_front_and_needs_both() {
    // Equally loud: centre. The rear at half of the front: half way to the front (a balance of 1 - 0.5 / 1).
    assert_eq!(
        fade_of(&[1.0, 1.0, 1.0, 0.8, 1.0, 1.0], &SURROUND),
        Some(0.0)
    );
    let half = fade_of(&[1.0, 1.0, 1.0, 0.8, 0.5, 0.5], &SURROUND).unwrap();
    assert!((half - 0.5).abs() < 1e-9);
    let rear = fade_of(&[0.5, 0.5, 0.5, 0.8, 1.0, 1.0], &SURROUND).unwrap();
    assert!((rear + 0.5).abs() < 1e-9, "the rear louder is negative");
    // A stereo node has no rear: no fade.
    assert_eq!(fade_of(&[1.0, 1.0], &[Ch::FrontLeft, Ch::FrontRight]), None);
    assert_eq!(fade_of(&[], &[]), None);
    assert_eq!(fade_text(0.0), "Center");
    assert_eq!(fade_text(0.4), "Front 40 %");
    assert_eq!(fade_text(-0.25), "Rear 25 %");
}

#[test]
fn a_fade_keeps_the_louder_group_and_the_subwoofer_and_reads_back_as_set() {
    let volumes = [1.0, 0.8, 1.0, 0.7, 1.0, 1.0];
    let to_rear = faded(&volumes, &SURROUND, -0.5);
    // The rear stays at its loudest, the front is attenuated by half, each channel by the same factor; the
    // low-frequency channel is nobody's.
    let expected = [0.5, 0.4, 0.5, 0.7, 1.0, 1.0];
    for (got, want) in to_rear.iter().zip(expected) {
        assert!((got - want).abs() < 1e-6, "{to_rear:?}");
    }
    assert!((fade_of(&to_rear, &SURROUND).unwrap() + 0.5).abs() < 1e-6);
    let to_front = faded(&volumes, &SURROUND, 0.75);
    assert!((fade_of(&to_front, &SURROUND).unwrap() - 0.75).abs() < 1e-6);
    assert!((to_front[0] - 1.0).abs() < 1e-6 && (to_front[4] - 0.25).abs() < 1e-6);
    // A silent group comes up to the target.
    let silent = faded(&[1.0, 1.0, 1.0, 0.5, 0.0, 0.0], &SURROUND, 0.0);
    assert!((silent[4] - 1.0).abs() < 1e-6);
    // Nothing to fade on stereo.
    assert_eq!(
        faded(&[0.3, 0.6], &[Ch::FrontLeft, Ch::FrontRight], 0.5),
        [0.3, 0.6]
    );
}

#[test]
fn a_surround_device_has_a_fade_and_a_subwoofer_and_stereo_has_neither() {
    let mut surround = node(
        1,
        "out.51",
        NodeKind::AudioSink,
        Some((&[1.0, 1.0, 1.0, 0.6, 0.5, 0.5], false)),
    );
    if let Some(volume) = surround.volume.as_mut() {
        volume.channels = SURROUND.to_vec();
    }
    surround.device_id = Some(77);
    let stereo = node(2, "out.2", NodeKind::AudioSink, Some((&[1.0, 1.0], false)));
    let view = sound_view(&[surround, stereo], &DefaultNodes::default());
    let (surround, stereo) = (&view.sinks[0], &view.sinks[1]);
    assert!((surround.fade.unwrap() - 0.5).abs() < 1e-6);
    assert!((surround.subwoofer.unwrap() - 0.6).abs() < 1e-6);
    assert_eq!(surround.card, Some(77));
    assert_eq!(
        (stereo.fade, stereo.subwoofer, stereo.card),
        (None, None, None)
    );
}

#[test]
fn over_amplified_streams_reach_a_wider_slider_and_read_back_as_they_are() {
    let mut stream = node(
        30,
        "stream.1",
        NodeKind::AudioOutputStream,
        Some((&[1.25], false)),
    );
    stream.application_name = "Player".to_owned();
    let view = sound_view(&[stream], &DefaultNodes::default());
    let narrow = stream_rows(&view, 1.0);
    let wide = stream_rows(&view, AMPLIFIED_MAX);
    assert_eq!(
        narrow[0].trailing[0],
        Trail::Slider {
            id: "volume",
            percent: 100.0,
            max: 100.0,
            enabled: true
        },
        "capped at 100 %"
    );
    assert_eq!(
        wide[0].trailing[0],
        Trail::Slider {
            id: "volume",
            percent: 125.0,
            max: 150.0,
            enabled: true
        }
    );
}

#[test]
fn the_volume_rows_have_no_icon_of_their_own_next_to_the_mute_button() {
    let page = crate::pages::connectivity::sound::page();
    for id in ["sound/output-volume", "sound/input-volume"] {
        assert_eq!(
            page.row(id).unwrap().icon,
            None,
            "{id}: the mute button is the icon"
        );
    }
    // The other rows keep theirs.
    assert_eq!(
        page.row("sound/output-device").unwrap().icon,
        Some("speaker")
    );
    assert_eq!(page.row("sound/balance").unwrap().icon, Some("balance"));
}

#[test]
fn the_page_places_over_amplification_fade_subwoofer_and_the_profiles() {
    let page = crate::pages::connectivity::sound::page();
    let ids: Vec<_> = page.rows().map(|row| row.id.as_str()).collect();
    for id in [
        ALLOW_ABOVE_100,
        "sound/fade",
        "sound/subwoofer",
        "sound/output-profile",
        "sound/input-profile",
    ] {
        assert!(ids.contains(&id), "no row {id}");
    }
}

#[test]
fn on_stereo_the_fade_and_subwoofer_rows_say_why_they_are_off() {
    let Some(fx) = PageFx::start("sound-fade-off") else {
        return;
    };
    for (row, reason) in [
        ("sound/fade", "The output device has no rear speakers"),
        (
            "sound/subwoofer",
            "The output device has no subwoofer channel",
        ),
        (
            "sound/output-profile",
            "The output device has no card profiles",
        ),
    ] {
        let report = fx.view.row(row).unwrap().report();
        assert_eq!(report["reason"], reason, "{row}: {report}");
    }
}

/// A 5.1 sink that belongs to the card with this global id.
fn make_surround(daemon: &pipewire::Daemon, card: u32) {
    let properties = format!(
        "{{ factory.name=support.null-audio-sink node.name=surround node.description=Surround \
         media.class=Audio/Sink device.id={card} audio.position=[ FL FR FC LFE RL RR ] object.linger=true \
         adapter.auto-port-config={{ mode=dsp monitor=false position=preserve }} }}"
    );
    let output = daemon.tool("pw-cli", &["create-node", "adapter", &properties]);
    assert!(
        output.status.success(),
        "pw-cli: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_fade_and_subwoofer_rows_drive_the_channels_of_a_surround_sink() {
    let Some(fx) = PageFx::start("sound-surround") else {
        return;
    };
    make_surround(&fx.daemon, 77);
    let state = state_of::<SoundState>(&fx.page);
    fx.wait("the surround sink", || {
        state.view.with(|view| {
            view.sinks
                .iter()
                .any(|sink| sink.name == "surround" && sink.fade.is_some())
        })
    });
    // The daemon's own default (what a session manager sets) wins over the configured one the page writes.
    fx.daemon
        .set_metadata("default.audio.sink", r#"{"name":"surround"}"#);
    fx.wait("the default", || {
        state
            .view
            .with(|view| view.sink().is_some_and(|sink| sink.name == "surround"))
    });
    fx.wait("the rows", || {
        ["sound/fade", "sound/subwoofer"]
            .iter()
            .all(|id| fx.view.row(id).is_some_and(|row| row.enabled()))
    });
    // The right end of the fade slider is all front: the rear channels go silent, the front ones stay.
    fx.click_track("sound/fade", 0.98);
    fx.wait("the fade", || {
        let linear = channel_volumes(&fx.daemon.props("surround").unwrap());
        linear.len() == 6 && linear[4] < 0.01 && linear[5] < 0.01 && linear[0] > 0.01
    });
    let control = fx
        .view
        .row("sound/fade")
        .unwrap()
        .control()
        .cloned()
        .unwrap();
    fx.wait("the words", || {
        control.value_text().get().starts_with("Front 9")
    });
    // The subwoofer slider moves the low-frequency channel and nothing else.
    let before = channel_volumes(&fx.daemon.props("surround").unwrap());
    fx.click_track("sound/subwoofer", 0.5);
    fx.wait("the subwoofer", || {
        let linear = channel_volumes(&fx.daemon.props("surround").unwrap());
        linear.len() == 6
            && (0.35..0.65).contains(&linear[3].cbrt())
            && linear[0] == before[0]
            && linear[4] == before[4]
    });
}

#[test]
fn the_over_amplification_key_widens_the_volume_sliders_to_150_per_cent() {
    let Some(fx) = PageFx::start("sound-overamp") else {
        return;
    };
    let state = state_of::<SoundState>(&fx.page);
    assert_eq!(state.max_volume(), 1.0);
    // Off: the right end is 100 %.
    fx.click_track("sound/output-volume", 0.99);
    fx.wait("full volume", || {
        let linear = channel_volumes(&fx.daemon.props("test-sink").unwrap());
        linear
            .first()
            .is_some_and(|v| (0.95..1.05).contains(&v.cbrt()))
    });
    let key = fx
        .page
        .store
        .value(&KeyRef::new(ALLOW_ABOVE_100))
        .expect("the key");
    key.set(Variant::Boolean(true))
        .expect("the key is writable");
    fx.wait("the wider limit", || state.max_volume() == AMPLIFIED_MAX);
    fx.driver.frame();
    // On: the same click at the right end is 150 %, on the cubic scale 1.5 (3.375 linear).
    fx.click_track("sound/output-volume", 0.99);
    fx.wait("the over-amplified volume", || {
        let linear = channel_volumes(&fx.daemon.props("test-sink").unwrap());
        linear.first().is_some_and(|v| v.cbrt() > 1.4)
    });
    // And a click in the middle is no longer half of 100 %: the track is 150 % wide.
    fx.click_track("sound/output-volume", 0.5);
    fx.wait("75 per cent", || {
        let linear = channel_volumes(&fx.daemon.props("test-sink").unwrap());
        linear
            .first()
            .is_some_and(|v| (0.65..0.85).contains(&v.cbrt()))
    });
}

#[test]
fn the_configuration_row_lists_the_cards_profiles_and_switches_through_wpctl() {
    let Some(fx) = PageFx::start("sound-profile") else {
        return;
    };
    let dir = crate::testing::tmp_dir("sound-profile-tools");
    let bin = dir.join("bin");
    crate::pages::connectivity::test_support::write_script(
        &bin,
        "pw-dump",
        &format!(
            "echo \"pw-dump $@\" >> \"$(dirname \"$0\")/log\"\ncat <<'EOT'\n{}\nEOT",
            cards::tests::DUMP
        ),
    );
    crate::pages::connectivity::test_support::write_script(
        &bin,
        "wpctl",
        r#"echo "wpctl $@" >> "$(dirname "$0")/log""#,
    );
    make_surround(&fx.daemon, 49);
    let state = state_of::<SoundState>(&fx.page);
    // The page's own state reads cards through these stand-ins.
    state.set_card_access(
        fx.page.services.clone(),
        crate::pages::connectivity::support::runner_of(&fx.page),
        CardTools {
            pw_dump: bin.join("pw-dump").display().to_string(),
            wpctl: bin.join("wpctl").display().to_string(),
            env: Vec::new(),
        },
    );
    fx.wait("the surround sink", || {
        state
            .view
            .with(|view| view.sinks.iter().any(|sink| sink.name == "surround"))
    });
    // The daemon's own default (what a session manager sets) wins over the configured one the page writes.
    fx.daemon
        .set_metadata("default.audio.sink", r#"{"name":"surround"}"#);
    fx.wait("the card", || {
        state.cards.with(|cards| cards.output.is_some())
    });
    assert_eq!(
        state
            .cards
            .with(|cards| cards.output.as_ref().map(|c| c.id)),
        Some(49)
    );
    let log = || std::fs::read_to_string(bin.join("log")).unwrap_or_default();
    assert!(
        log().contains("pw-dump 49"),
        "the card of the node's device.id: {}",
        log()
    );
    fx.wait("the row", || {
        fx.view
            .row("sound/output-profile")
            .is_some_and(|row| row.enabled())
    });
    // The dropdown shows the available profiles; choosing one runs wpctl with the card and the profile's index.
    let dropdown = fx
        .view
        .row("sound/output-profile")
        .unwrap()
        .control()
        .cloned()
        .unwrap();
    assert_eq!(dropdown.value_text().get(), "Analog Stereo Output");
    fx.driver.click(dropdown.item());
    fx.wait("the menu", || {
        fx.page
            .overlay
            .entries()
            .iter()
            .any(|(entry, _)| entry == "Analog Stereo Duplex")
    });
    assert!(
        !fx.page
            .overlay
            .entries()
            .iter()
            .any(|(entry, _)| entry == "Digital Stereo (HDMI) Output"),
        "an unplugged profile is not offered"
    );
    assert!(fx.page.overlay.activate("Analog Stereo Duplex"));
    fx.wait("the command", || log().contains("wpctl set-profile 49 3"));
}
